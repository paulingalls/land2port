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
    let detection = usls::Hbb::from_xywh(0., 0., 10., 10.);
    let timing = SmoothingTiming { window: 4, frame_rate: 6. };
    for &(x, cut) in positions {
        let crop = crop::CropResult::Single(crop::CropArea::new(x, 0., 54., 72.));
        processor
            .process_frame_with_smoothing(&img, &crop, &[&detection], cut, &args, &mut sink, timing)
            .unwrap();
    }
    processor.finalize_processing(&args, &mut sink).unwrap();
    sink.finalize().unwrap();
    let output = std::process::Command::new("ffmpeg")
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
        150,
    );
    assert!(
        matches!(values.as_slice(), [0..=10, 0..=10, 245..=255]),
        "{values:?}"
    );
}
