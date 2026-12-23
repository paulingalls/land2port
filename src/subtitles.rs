use crate::cli::Args;
use crate::image::CutDetector;
use crate::video_source::VideoSource;
use crate::{inference, metrics};
use anyhow::{Context, Result};
use image::imageops::{FilterType, crop_imm, resize};
use std::path::Path;
use usls::{Config, DType, Image, Model, models::DB};

const SCAN_WIDTH: u32 = 960;
const STEADY: f32 = 0.006;
const CENTRED: f32 = 0.012;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Centre(pub(crate) f32, pub(crate) f32);

impl Centre {
    fn matches(self, other: Self) -> bool {
        (self.0 - other.0).abs() <= STEADY && (self.1 - other.1).abs() <= STEADY
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Line {
    pub(crate) centre: Centre,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl Line {
    fn eligible(self) -> bool {
        self.width >= 0.06 && (0.025..=0.12).contains(&self.height)
    }

    fn adjacent(self, lower: Self) -> bool {
        let small = self.height.min(lower.height);
        let gap = lower.centre.1 - self.centre.1 - (self.height + lower.height) / 2.;
        (-0.5 * small..=0.8 * small).contains(&gap) && self.height.max(lower.height) <= 1.5 * small
    }

    fn left(self) -> f32 {
        self.centre.0 - self.width / 2.
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Pair(Centre, Centre);

impl Pair {
    fn matches(self, other: Self) -> bool {
        self.0.matches(other.0) && self.1.matches(other.1)
    }
}

#[derive(Default)]
struct ShotEvidence {
    // Lines that count only at positions a confirmed pair holds. A line on its
    // own fills both places.
    candidates: Vec<Pair>,
    confirmed: bool,
}

pub(crate) struct Scan {
    next_sample: f64,
    shots: Vec<ShotEvidence>,
    previous: Vec<Pair>,
    // Starts of two-sample runs. Compare the third sample to the start so
    // gradual drift cannot qualify as stationary.
    steady_starts: Vec<Pair>,
    anchors: Vec<Centre>,
}

impl Scan {
    pub(crate) fn new() -> Self {
        Self {
            next_sample: 0.,
            shots: vec![ShotEvidence::default()],
            previous: Vec::new(),
            steady_starts: Vec::new(),
            anchors: Vec::new(),
        }
    }

    pub(crate) fn observe(
        &mut self,
        time: f64,
        cut: bool,
        ocr: impl FnOnce() -> Result<Vec<Line>>,
    ) -> Result<()> {
        if cut {
            self.shots.push(ShotEvidence::default());
            self.previous.clear();
            self.steady_starts.clear();
            self.next_sample = time;
        }
        if time < self.next_sample {
            return Ok(());
        }
        self.next_sample = time + 1.;

        let mut lines = ocr()?;
        lines.retain(|line| line.eligible());
        lines.sort_unstable_by(|a, b| a.centre.1.total_cmp(&b.centre.1));
        let shot = self.shots.last_mut().unwrap();
        let mut pairs = Vec::new();
        let mut grouped = vec![false; lines.len()];
        for (index, &upper) in lines.iter().enumerate() {
            for (lower_index, &lower) in lines.iter().enumerate().skip(index + 1) {
                if !upper.adjacent(lower) {
                    continue;
                }
                let centred = (upper.centre.0 - lower.centre.0).abs() <= CENTRED;
                let left_aligned = (upper.left() - lower.left()).abs() <= CENTRED;
                if centred || left_aligned {
                    grouped[index] = true;
                    grouped[lower_index] = true;
                }
                if centred && !left_aligned {
                    pairs.push(Pair(upper.centre, lower.centre));
                }
            }
        }

        // A transient pair or strap cannot qualify through just one of its lines.
        if !shot.confirmed {
            let singles = lines
                .into_iter()
                .zip(grouped)
                .filter(|(_, grouped)| !grouped)
                .map(|(line, _)| Pair(line.centre, line.centre));
            for candidate in singles.chain(pairs.iter().copied()) {
                if shot.candidates.last() != Some(&candidate) {
                    shot.candidates.push(candidate);
                }
            }
        }
        for &start in &self.steady_starts {
            if pairs.iter().any(|&pair| start.matches(pair)) {
                if self.anchors.last_chunk::<2>() != Some(&[start.0, start.1]) {
                    self.anchors.extend([start.0, start.1]);
                }
                shot.confirmed = true;
                shot.candidates = Vec::new();
            }
        }
        self.steady_starts.clear();
        self.steady_starts.extend(
            self.previous
                .iter()
                .copied()
                .filter(|&start| pairs.iter().any(|&pair| start.matches(pair))),
        );
        self.previous = pairs;

        Ok(())
    }

    pub(crate) fn finish(mut self) -> ShotLayouts {
        self.anchors
            .sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        self.anchors.dedup();
        let anchored = |line: Centre| {
            let first = self.anchors.partition_point(|a| a.0 < line.0 - STEADY);
            self.anchors[first..]
                .iter()
                .take_while(|a| a.0 <= line.0 + STEADY)
                .any(|&anchor| line.matches(anchor))
        };
        let subtitled = self
            .shots
            .iter()
            .map(|shot| {
                shot.confirmed
                    || shot
                        .candidates
                        .iter()
                        .any(|pair| anchored(pair.0) && anchored(pair.1))
            })
            .collect();
        ShotLayouts { subtitled, shot: 0 }
    }
}

pub(crate) struct ShotLayouts {
    subtitled: Vec<bool>,
    shot: usize,
}

impl ShotLayouts {
    pub(crate) fn letterbox(&mut self, cut: bool) -> Result<bool> {
        self.shot += usize::from(cut);
        self.subtitled
            .get(self.shot)
            .copied()
            .context("subtitle scan missed a shot")
    }
}

// Edges in OCR input pixels: left, top, right, bottom.
type Edges = [f32; 4];

// OCR splits widely spaced lines, such as large capitals, into words.
fn join_words(mut words: Vec<Edges>) -> Vec<Edges> {
    words.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    let mut lines: Vec<Edges> = Vec::new();
    for word in words {
        let height = word[3] - word[1];
        let line = lines.iter_mut().find(|line| {
            let small = height.min(line[3] - line[1]);
            let large = height.max(line[3] - line[1]);
            let rise = (word[1] + word[3] - line[1] - line[3]).abs() / 2.;
            rise <= 0.25 * small
                && large <= 1.5 * small
                && (-small..=0.3 * small).contains(&(word[0] - line[2]))
        });
        if let Some(line) = line {
            line[1] = line[1].min(word[1]);
            line[2] = line[2].max(word[2]);
            line[3] = line[3].max(word[3]);
        } else {
            lines.push(word);
        }
    }
    lines
}

pub(crate) fn scan(args: &Args) -> Result<Option<ShotLayouts>> {
    if !Path::new(&args.source).is_file() {
        eprintln!("Subtitle scan skipped. A local regular file is required.");
        return Ok(None);
    }
    metrics::time("subtitle_scan", || {
        let source = VideoSource::open(&args.source, 1)?;
        let mut detector = CutDetector::new(args.cut_similarity, args.cut_start);
        // Keep PP-OCR's box expansion consistent across source resolutions.
        // The lower region fits a short input tensor, including at 4:3.
        let model = Config::ppocr_det_v5_mobile()
            .with_model_dtype(DType::Fp16)
            .with_model_device(args.device.parse()?)
            .with_model_ixx(0, 2, 288)
            .with_model_ixx(0, 3, SCAN_WIDTH as usize);
        let mut model = DB::new(model.commit()?)?;
        let mut scan = Scan::new();
        let seconds_per_tick = f64::from(source.time_base);

        while let Some(batch) = source.next_batch()? {
            for (frame, time) in batch.images.into_iter().zip(batch.times) {
                let cut = detector.is_cut(&frame)?;
                scan.observe(time.pts as f64 * seconds_per_tick, cut, || {
                    let top = frame.height() * 3 / 5;
                    let height = frame.height() - top;
                    let crop = crop_imm(&frame.image, 0, top, frame.width(), height);
                    let scaled_height = (height as f64 * f64::from(SCAN_WIDTH)
                        / f64::from(frame.width()))
                    .round()
                    .max(1.) as u32;
                    let input = Image::from(resize(
                        &*crop,
                        SCAN_WIDTH,
                        scaled_height,
                        FilterType::Triangle,
                    ));
                    let result = metrics::time("subtitle_ocr", || {
                        inference::run(|| model.forward(std::slice::from_ref(&input)))
                    })?;
                    let text = result
                        .first()
                        .context("subtitle OCR returned no frame result")?;
                    let x = SCAN_WIDTH as f32;
                    let y = scaled_height as f32 * frame.height() as f32 / height as f32;
                    let offset = top as f32 / frame.height() as f32;
                    let words = text
                        .hbbs
                        .iter()
                        .filter(|word| {
                            word.confidence()
                                .is_some_and(|p| p >= args.text_prob_threshold)
                        })
                        .map(|word| [word.xmin(), word.ymin(), word.xmax(), word.ymax()])
                        .collect();
                    Ok(join_words(words)
                        .into_iter()
                        .map(|[left, top, right, bottom]| Line {
                            centre: Centre((left + right) / 2. / x, offset + (top + bottom) / 2. / y),
                            width: (right - left) / x,
                            height: (bottom - top) / y,
                        })
                        .collect())
                })?;
            }
        }
        Ok(Some(scan.finish()))
    })
}
