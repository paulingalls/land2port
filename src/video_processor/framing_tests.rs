use super::render_tests::{Input, render_frames};
use crate::history_smoothing_video_processor::HistorySmoothingVideoProcessor;
use crate::simple_smoothing_video_processor::SimpleSmoothingVideoProcessor;
use super::VideoProcessor;

const SOURCE: (u32, u32) = (192, 108);
const LEFT: f32 = 41.;
const RIGHT: f32 = 151.;
const MIDDLE: f32 = 96.;
const WINDOW: usize = 8;

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 2., "camera at {actual}, expected {expected}");
}

#[test]
fn loss_holds_subject_until_new_shot() {
    fn check(processor: impl VideoProcessor, window: usize) {
        let mut frames = Vec::new();
        frames.extend((0..12).map(|_| Input::empty()));
        frames.extend((0..16).map(|_| Input::subject(LEFT)));
        frames.extend((0..16).map(|_| Input::empty()));
        frames.push(Input { cut: true, ..Input::empty() });
        frames.extend((0..11).map(|_| Input::empty()));
        frames.extend((0..16).map(|_| Input::subject(RIGHT)));
        frames.extend((0..16).map(|_| Input::empty()));
        let pictures = render_frames(processor, SOURCE, 24, window, &[], &frames,
            |p| (p.camera(SOURCE.0), p.identity()));
        let identities: Vec<_> = pictures.iter().map(|&(_, id)| id).collect();
        assert_eq!(identities, (0..frames.len()).collect::<Vec<_>>());
        near(pictures[0].0, MIDDLE);
        near(pictures[44].0, MIDDLE);
        for &(camera, _) in &pictures[28..44] {
            near(camera, LEFT);
        }
        for &(camera, _) in &pictures[72..] {
            near(camera, RIGHT);
        }
    }
    check(HistorySmoothingVideoProcessor::new(), WINDOW);
    check(SimpleSmoothingVideoProcessor::new(), WINDOW);
    check(SimpleSmoothingVideoProcessor::new(), 0);
}

#[test]
fn graphic_during_loss_preserves_full_frame() {
    for flags in ["--keep-text", "--prioritize-text"] {
        let mut frames: Vec<_> = (0..12).map(|_| Input::subject(LEFT)).collect();
        frames.extend((0..12).map(|_| Input {
            graphic: true,
            ..if flags == "--keep-text" { Input::empty() } else { Input::subject(RIGHT) }
        }));
        frames.extend((0..12).map(|_| Input::empty()));
        frames.extend((0..12).map(|_| Input::subject(LEFT)));
        let pictures = render_frames(HistorySmoothingVideoProcessor::new(), SOURCE, 24,
            WINDOW, &[flags], &frames, |p| (p.camera(SOURCE.0), p.row(99)[54], p.row(68)[102]));
        let (_, lower, right) = pictures[20];
        assert!(lower < 10 && right > 180, "graphic clipped or scaled as Single: {lower}, {right}");
        for &(camera, _, _) in &pictures[28..36] {
            near(camera, LEFT);
        }
    }
}
