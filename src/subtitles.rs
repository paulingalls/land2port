use crate::cli::Args;
use crate::image::CutDetector;
use crate::video_source::VideoSource;
use crate::{inference, metrics};
use anyhow::{Context, Result, ensure};
use image::imageops::{FilterType, crop_imm, resize};
use std::ops::Range;
use std::path::Path;
use usls::{Config, DType, Image, Model, models::DB};

const SCAN_WIDTH: u32 = 960;
const STEADY: f32 = 0.006;
const CENTRED: f32 = 0.012;
// Wipes and dissolves join separate shots without a cut, so a longer stretch
// without subtitles gets ordinary framing. OCR can miss lines for 11 seconds in
// shots that are subtitled throughout.
const LONGEST_GAP: f64 = 15.;
// A blurred transition can count as a shot of a frame or two. Cropping it
// between subtitled shots would flash.
const SHORTEST_GAP: f64 = 1.;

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

struct Sample {
    frame: usize,
    time: f64,
    // Lines that count only at positions a confirmed pair holds. A line on its
    // own fills both places.
    candidates: Vec<Pair>,
}

struct Shot {
    frame: usize,
    time: f64,
    samples: Vec<Sample>,
}

pub(crate) struct Scan {
    frame: usize,
    time: f64,
    next_sample: f64,
    shots: Vec<Shot>,
    previous: Vec<Pair>,
    // Starts of two-sample runs. Compare the third sample to the start so
    // gradual drift cannot qualify as stationary.
    steady_starts: Vec<Pair>,
    anchors: Vec<Centre>,
}

impl Scan {
    pub(crate) fn new() -> Self {
        Self {
            frame: 0,
            time: 0.,
            next_sample: 0.,
            shots: Vec::new(),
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
        let frame = self.frame;
        self.frame += 1;
        self.time = time;
        if cut || frame == 0 {
            self.shots.push(Shot {
                frame,
                time,
                samples: Vec::new(),
            });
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
        let candidates = lines
            .into_iter()
            .zip(grouped)
            .filter(|(_, grouped)| !grouped)
            .map(|(line, _)| Pair(line.centre, line.centre))
            .chain(pairs.iter().copied())
            .collect();
        self.shots.last_mut().unwrap().samples.push(Sample {
            frame,
            time,
            candidates,
        });
        for &start in &self.steady_starts {
            if pairs.iter().any(|&pair| start.matches(pair)) {
                if self.anchors.last_chunk::<2>() != Some(&[start.0, start.1]) {
                    self.anchors.extend([start.0, start.1]);
                }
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
        let subtitled = |sample: &Sample| {
            sample
                .candidates
                .iter()
                .any(|pair| anchored(pair.0) && anchored(pair.1))
        };
        let mut spans: Vec<Range<usize>> = Vec::new();
        let (mut whole_until, mut whole_until_time) = (0, f64::NEG_INFINITY);
        for (index, shot) in self.shots.iter().enumerate() {
            let (end, end_time) = self
                .shots
                .get(index + 1)
                .map_or((self.frame, self.time), |next| (next.frame, next.time));
            let mut found = false;
            // Everything in the shot before this point already has its layout.
            let (mut settled, mut settled_time) = (shot.frame, shot.time);
            for (index, sample) in shot.samples.iter().enumerate() {
                if !subtitled(sample) {
                    continue;
                }
                let start = if sample.time - settled_time > LONGEST_GAP {
                    // The line can appear at any time after the sample before it.
                    shot.samples[index - 1].frame
                } else if !found && shot.time - whole_until_time < SHORTEST_GAP {
                    whole_until
                } else {
                    settled
                };
                (settled, settled_time) = shot
                    .samples
                    .get(index + 1)
                    .map_or((end, end_time), |next| (next.frame, next.time));
                spans.push(start..settled);
                found = true;
            }
            if found && end_time - settled_time <= LONGEST_GAP {
                spans.push(settled..end);
                (whole_until, whole_until_time) = (end, end_time);
            }
        }
        ShotLayouts {
            spans,
            frames: self.frame,
            next: 0,
        }
    }
}

pub(crate) struct ShotLayouts {
    // In source order, without overlaps.
    spans: Vec<Range<usize>>,
    frames: usize,
    next: usize,
}

impl ShotLayouts {
    /// Whether the next frame, in source order, needs the whole picture.
    pub(crate) fn letterbox(&mut self) -> Result<bool> {
        let frame = self.next;
        ensure!(frame < self.frames, "subtitle scan missed frame {frame}");
        self.next += 1;
        let span = self.spans.partition_point(|span| span.end <= frame);
        Ok(self
            .spans
            .get(span)
            .is_some_and(|span| span.contains(&frame)))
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
