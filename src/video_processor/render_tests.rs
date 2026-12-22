use super::*;
use crate::history_smoothing_video_processor::HistorySmoothingVideoProcessor;
use crate::simple_smoothing_video_processor::SimpleSmoothingVideoProcessor;
use argh::FromArgs;
use image::{Rgb, RgbImage};

// A white stripe is visible only when the crop moves to the new position.
fn render_cuts(
    mut processor: impl VideoProcessor,
    positions: &[(f32, bool)],
    stripe: u32,
) -> Vec<u8> {
    let args = Args::from_args(&["land2port"], &["--headless"]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cuts.mp4");
    let mut sink = VideoSink::new(&path, (6, 1).into(), (1, 6).into());
    sink.queue_times(
        (0..positions.len() as i64)
            .map(|pts| crate::video_source::Timing { pts, duration: 1 })
            .collect(),
    );
    let img = usls::Image::from(RgbImage::from_fn(320, 72, |x, _| {
        Rgb([if x >= stripe { 255 } else { 0 }; 3])
    }));
    let mut target = ShotTarget::default();
    let timing = SmoothingTiming {
        window: 4,
        frame_rate: 6.,
    };
    for &(x, cut) in positions {
        let detection = usls::Hbb::from_xywh(x + 23., 0., 8., 8.);
        render_frame(
            &mut processor,
            &mut target,
            &img,
            &[&detection],
            false,
            cut,
            &args,
            &mut sink,
            timing,
        )
        .unwrap();
    }
    processor.finalize_processing(&args, &mut sink).unwrap();
    sink.finalize().unwrap();
    let output = std::process::Command::new("nice")
        .args(["-n", "15", "ffmpeg"])
        .args(["-v", "error", "-i"])
        .arg(&path)
        .args(["-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .output()
        .unwrap();
    assert!(output.status.success());
    output
        .stdout
        .as_chunks::<{ 72 * 128 }>()
        .0
        .iter()
        .map(|f| f[50 * 72 + 60])
        .collect()
}

#[test]
fn simple_smoothing_resets_even_for_a_small_change_at_a_cut() {
    let values = render_cuts(
        SimpleSmoothingVideoProcessor::new(),
        &[(0., false), (20., false), (20., true)],
        55,
    );
    assert!(
        matches!(values.as_slice(), [0..=10, 0..=10, 245..=255]),
        "{values:?}"
    );
}

#[test]
fn new_scene_cannot_steer_buffered_frames_from_the_old_scene() {
    let values = render_cuts(
        HistorySmoothingVideoProcessor::new(),
        &[(0., false), (200., false), (200., true)],
        100,
    );
    assert!(
        matches!(values.as_slice(), [0..=10, 0..=10, 245..=255]),
        "{values:?}"
    );
}

pub(super) struct Input {
    pub centres: Vec<f32>,
    pub boxes: Option<Vec<(f32, f32)>>,
    pub cut: bool,
    pub graphic: bool,
}

impl Input {
    pub(super) fn subject(x: f32) -> Self {
        Self {
            centres: vec![x],
            boxes: None,
            cut: false,
            graphic: false,
        }
    }

    pub(super) fn empty() -> Self {
        Self {
            centres: vec![],
            boxes: None,
            cut: false,
            graphic: false,
        }
    }
}

pub(super) struct Picture<'a> {
    pixels: &'a [u8],
    width: usize,
}

impl Picture<'_> {
    pub(super) fn row(&self, y: usize) -> &[u8] {
        &self.pixels[y * self.width..(y + 1) * self.width]
    }

    pub(super) fn camera(&self, source_width: u32) -> f32 {
        let row = self.row(self.width * 10 / 16);
        let mean = row.iter().map(|&p| f32::from(p)).sum::<f32>() / self.width as f32;
        (mean - 24.) * source_width as f32 / 192. + 0.5
    }

    pub(super) fn shows_subject(&self) -> bool {
        let row = self.row(self.width * 15 / 16);
        row.iter().any(|&luma| luma > 235)
    }

    pub(super) fn graphic_identity(&self, source_width: u32) -> usize {
        (0..8).map(|bit| {
            let y = self.width * 2 / 9 + (bit * 4 + 2) * self.width / source_width as usize;
            usize::from(self.row(y)[self.width / 2] > 128) << bit
        }).sum()
    }

    pub(super) fn identity(&self) -> usize {
        (0..8)
            .map(|bit| {
                let row = self.row(self.width / 9 + (bit * 4 + 2) * 4 / 3);
                usize::from(row[self.width / 2] > 128) << bit
            })
            .sum()
    }
}

pub(super) fn render_frames<T>(
    processor: impl VideoProcessor,
    source: (u32, u32),
    rate: usize,
    window: usize,
    flags: &[&str],
    frames: &[Input],
    measure: impl FnMut(Picture<'_>) -> T,
) -> Vec<T> {
    render_sequence(processor, source, rate, window, flags, frames, |frames, _| frames, measure)
}

pub(super) fn render_sequence<T>(
    mut processor: impl VideoProcessor,
    source: (u32, u32),
    rate: usize,
    window: usize,
    flags: &[&str],
    frames: &[Input],
    stage: impl FnOnce(Vec<GraphicFrame>, &Args) -> Vec<GraphicFrame>,
    mut measure: impl FnMut(Picture<'_>) -> T,
) -> Vec<T> {
    let (width, height) = source;
    let args = Args::from_args(&["land2port"], &[&["--headless"][..], flags].concat()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("framing.mp4");
    let mut sink = VideoSink::new(&path, (rate as i32, 1).into(), (1, rate as i32).into());
    sink.queue_times(
        (0..frames.len() as i64)
            .map(|pts| crate::video_source::Timing { pts, duration: 1 })
            .collect(),
    );
    let timing = SmoothingTiming {
        window,
        frame_rate: rate as f64,
    };
    let mut target = ShotTarget::default();
    let input = frames.iter().enumerate().map(|(index, frame)| {
        let image = usls::Image::from(RgbImage::from_fn(width, height, |x, y| {
            let value = if y < 32 {
                if index & (1 << (y / 4)) == 0 { 16 } else { 240 }
            } else if y >= height * 3 / 5
                && y < height * 7 / 10
                && frame
                    .centres
                    .iter()
                    .any(|&centre| (x as f32 - centre).abs() < 2.)
            {
                255
            } else {
                24 + (192 * x / width) as u8
            };
            Rgb([value; 3])
        }));
        let boxes = frame
            .boxes
            .clone()
            .unwrap_or_else(|| frame.centres.iter().map(|&x| (x, 8.)).collect());
        let objects: Vec<_> = boxes
            .into_iter()
            .map(|(x, size)| usls::Hbb::from_xywh(x - size / 2., height as f32 / 2., size, size))
            .collect();
        GraphicFrame {
            frame: DetectedFrame { image, detection: usls::Y::default(), objects, is_cut: frame.cut },
            text: None,
            is_graphic: frame.graphic,
        }
    }).collect();
    for ready in stage(input, &args) {
        let frame = &ready.frame;
        let objects = if graphics::enabled(&args) {
            ready.crop_objects(&args)
        } else {
            frame.objects.iter().collect()
        };
        render_frame(
            &mut processor,
            &mut target,
            &frame.image,
            &objects,
            ready.is_graphic,
            frame.is_cut,
            &args,
            &mut sink,
            timing,
        )
        .unwrap();
    }
    processor.finalize_processing(&args, &mut sink).unwrap();
    sink.finalize().unwrap();
    let output = std::process::Command::new("nice")
        .args(["-n", "15", "ffmpeg"])
        .args(["-v", "error", "-i"])
        .arg(&path)
        .args([
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "-threads",
            "1",
            "-",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let width = height as usize;
    let pixels_per_frame = width * ((width * 16 / 9) & !1);
    assert_eq!(output.stdout.len(), pixels_per_frame * frames.len());
    output
        .stdout
        .chunks_exact(pixels_per_frame)
        .map(|pixels| measure(Picture { pixels, width }))
        .collect()
}

#[test]
fn unrelated_far_faces_cannot_confirm_each_other() {
    for initial in [Some(41.), None] {
        let frames: Vec<_> = (0..90)
            .map(|i| match i {
                0..=23 => initial.map_or_else(Input::empty, Input::subject),
                26 => Input::subject(290.),
                36 => Input::subject(285.),
                46..=49 => Input::subject(300.),
                55 => Input::subject(260.),
                // One face on every frame, never twice in the same place.
                60..=68 => {
                    Input::subject([290., 110., 230., 80., 260., 120., 300., 90., 220.][i - 60])
                }
                _ => Input::empty(),
            })
            .collect();
        let cameras = render_frames(
            HistorySmoothingVideoProcessor::new(),
            (320, 108),
            24,
            24,
            &[],
            &frames,
            |p| p.camera(320),
        );
        for (i, camera) in cameras.into_iter().enumerate() {
            let expected = initial.unwrap_or(160.);
            assert!(
                (camera - expected).abs() < 2.5,
                "frame {i}: {camera} vs {expected}"
            );
        }
    }
}

#[test]
fn sparse_far_target_needs_half_the_frames() {
    for interval in [2, 3] {
        let frames: Vec<_> = (0..72)
            .map(|i| match i {
                0..=23 => Input::subject(41.),
                36..=59 if (i - 36) % interval == 0 => Input::subject(132. + (i - 36) as f32),
                _ => Input::empty(),
            })
            .collect();
        let cameras = render_frames(
            HistorySmoothingVideoProcessor::new(),
            (192, 108),
            24,
            24,
            &[],
            &frames,
            |p| p.camera(192),
        );
        if interval == 2 {
            assert!(
                cameras[..36]
                    .iter()
                    .all(|&camera| (camera - 41.).abs() < 2.)
            );
            assert!(cameras[36] > 43., "first observation did not start the pan");
            assert!(
                cameras[71] > 145.,
                "alternating observations did not sustain the pan"
            );
        } else {
            assert!(cameras.into_iter().all(|camera| (camera - 41.).abs() < 2.));
        }
    }
}
