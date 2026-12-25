use super::render_tests::{Input, Picture, render_sequence};
use super::*;
use crate::history_smoothing_video_processor::HistorySmoothingVideoProcessor;
use crate::simple_smoothing_video_processor::SimpleSmoothingVideoProcessor;
use usls::Hbb;

mod body;
mod close_pair_opening;
mod edge_cut;
mod opening_split;
mod refused_split;
mod separate_pair;
mod small_second;
mod small_third;
mod split;
mod standout;
mod steady_split;

const SOURCE: (u32, u32) = (320, 180);
const RATE: usize = 24;
const WINDOW: usize = 8;

#[derive(Default, Clone)]
struct Frame {
    faces: Vec<Hbb>,
    heads: Vec<Hbb>,
    bodies: Vec<Hbb>,
    marks: Vec<(f32, f32, u8)>,
    cut: bool,
    graphic: bool,
}

fn face(x: f32, y: f32, size: f32, score: f32) -> Hbb {
    Hbb::default()
        .with_cxcywh(x, y, size, size)
        .with_name("face")
        .with_confidence(score)
}

fn head(x: f32, y: f32, size: f32) -> Hbb {
    Hbb::default().with_cxcywh(x, y, size, size).with_name("head")
}

type Selection = Vec<(f32, f32)>;

/// Shows the scene at each given index again a quarter second later, which is how
/// long a face must be seen before it can be followed.
fn render_settled<T>(
    settle: &[usize],
    flags: &[&str],
    frames: &[Frame],
    measure: impl FnMut(Picture<'_>) -> T,
) -> (Vec<T>, Vec<usize>, Vec<Selection>) {
    let (mut settled, mut times, mut pts) = (Vec::new(), Vec::new(), 0);
    for (index, frame) in frames.iter().enumerate() {
        settled.push(frame.clone());
        times.push(pts);
        if settle.contains(&index) {
            pts += RATE as i64 / 4;
            settled.push(Frame {
                cut: false,
                ..frame.clone()
            });
            times.push(pts);
        }
        pts += 1;
    }
    let clock = Some(((1, RATE as i32).into(), times.as_slice()));
    let simple = SimpleSmoothingVideoProcessor::new();
    render_timed(SOURCE, simple, 0, flags, &settled, clock, measure)
}

fn render<T>(
    processor: impl VideoProcessor,
    window: usize,
    flags: &[&str],
    frames: &[Frame],
    measure: impl FnMut(Picture<'_>) -> T,
) -> (Vec<T>, Vec<usize>, Vec<Selection>) {
    render_sized(SOURCE, processor, window, flags, frames, measure)
}

fn render_sized<T>(
    source: (u32, u32),
    processor: impl VideoProcessor,
    window: usize,
    flags: &[&str],
    frames: &[Frame],
    measure: impl FnMut(Picture<'_>) -> T,
) -> (Vec<T>, Vec<usize>, Vec<Selection>) {
    render_timed(source, processor, window, flags, frames, None, measure)
}

fn render_timed<T>(
    source: (u32, u32),
    processor: impl VideoProcessor,
    window: usize,
    flags: &[&str],
    frames: &[Frame],
    clock: Option<(video_rs::ffmpeg::Rational, &[i64])>,
    measure: impl FnMut(Picture<'_>) -> T,
) -> (Vec<T>, Vec<usize>, Vec<Selection>) {
    let mut calls = Vec::new();
    let mut selected = Vec::new();
    let pictures = render_sequence(
        processor,
        source,
        RATE,
        window,
        flags,
        &(0..frames.len())
            .map(|_| Input::empty())
            .collect::<Vec<_>>(),
        |input, args| {
            let time_base = clock.map_or((1, RATE as i32).into(), |(base, _)| base);
            let mut followed = FollowedFaces::new(time_base);
            let mut still = StillFaces::new(RATE as f64);
            let mut ready = Vec::new();
            for (index, (input, scenario)) in input.into_iter().zip(frames).enumerate() {
                let mut detection = usls::Y::default();
                detection.hbbs.clone_from(&scenario.faces);
                let image = if scenario.marks.is_empty() {
                    input.frame.image
                } else {
                    usls::Image::from(image::RgbImage::from_fn(source.0, source.1, |x, y| {
                        let luma = scenario
                            .marks
                            .iter()
                            .find(|&&(cx, cy, _)| {
                                (x as f32 - cx).abs() < 6. && (y as f32 - cy).abs() < 6.
                            })
                            .map_or(24 + (192 * x / source.0) as u8, |&(_, _, luma)| luma);
                        image::Rgb([luma; 3])
                    }))
                };
                let frame = DetectedFrame::new(
                    image,
                    detection,
                    scenario.cut,
                    args,
                    &mut followed,
                    clock.map_or(index as i64, |(_, times)| times[index]),
                    Some(|_: &usls::Image| {
                        calls.push(index);
                        Ok(scenario.heads.iter().chain(&scenario.bodies).cloned().collect())
                    }),
                )
                .unwrap();
                selected.push(frame.objects.iter().map(|b| (b.cx(), b.cy())).collect());
                ready.extend(still.push(frame, args));
            }
            ready.extend(still.finish());
            ready
                .into_iter()
                .zip(frames)
                .map(|(frame, scenario)| GraphicFrame {
                    frame,
                    text: None,
                    is_graphic: scenario.graphic,
                })
                .collect()
        },
        measure,
    );
    (pictures, calls, selected)
}

#[test]
fn the_camera_follows_the_lost_face_and_pans_through_both_handoffs() {
    let frames: Vec<_> = (0..78)
        .map(|i| {
            let x =
                72. + (i as f32 - 12.).clamp(0., 32.) * 4. + (i as f32 - 53.).clamp(0., 12.) * 4.;
            let mut frame = Frame {
                marks: vec![(x, 106., 255)],
                ..Frame::default()
            };
            if (12..53).contains(&i) {
                frame.heads.push(head(x, 106., 48.));
            } else {
                frame.faces.push(face(x, 106., 28., 0.95));
            }
            frame
        })
        .collect();
    let measure = |p: Picture<'_>| (p.camera(SOURCE.0), p.shows_subject());
    let (history, _, _) = render(
        HistorySmoothingVideoProcessor::new(),
        WINDOW,
        &[],
        &frames,
        measure,
    );
    let (simple, _, _) = render(
        SimpleSmoothingVideoProcessor::new(),
        WINDOW,
        &[],
        &frames,
        measure,
    );
    let (immediate, _, _) = render(
        SimpleSmoothingVideoProcessor::new(),
        0,
        &[],
        &frames,
        measure,
    );
    for (mode, pictures) in [
        ("history", &history),
        ("simple", &simple),
        ("zero", &immediate),
    ] {
        for (index, x) in [(0, 72.), (51, 200.), (77, 248.)] {
            let (camera, visible) = pictures[index];
            assert!(
                visible && (camera - x).abs() < if mode == "simple" { 25. } else { 10. },
                "{mode} frame {index}: {camera}, visible={visible}"
            );
        }
    }
    for (range, from, to) in [(10..48, 72., 200.), (50..74, 200., 248.)] {
        let cameras: Vec<_> = history[range].iter().map(|&(x, _)| x).collect();
        let intermediates = cameras
            .windows(2)
            .filter(|step| step[1] > from + 5. && step[1] < to - 5. && step[1] - step[0] > 2.)
            .count();
        assert!(intermediates >= 3, "{cameras:?}");
        assert!(
            cameras
                .windows(2)
                .all(|step| (step[1] - step[0]).abs() < 15.),
            "{cameras:?}"
        );
    }
}

#[test]
fn joint_inference_is_demanded_once_and_cannot_carry_identity_across_a_cut() {
    let a = |x, score| face(x, 100., 28., score);
    let b = face(155., 100., 28., 0.95);
    let frames = [
        Frame {
            heads: vec![head(90., 100., 50.)],
            ..Frame::default()
        },
        Frame {
            faces: vec![a(90., 0.95), b.clone()],
            ..Frame::default()
        },
        Frame {
            faces: vec![b.clone(), a(90., 0.5)],
            ..Frame::default()
        },
        Frame {
            faces: vec![a(90., 0.49), b.clone()],
            heads: vec![
                head(125., 100., 48.),
                head(93., 100., 50.),
                head(96., 100., 48.),
                head(155., 100., 50.),
            ],
            ..Frame::default()
        },
        Frame {
            faces: vec![b.clone()],
            heads: vec![head(105., 100., 50.)],
            ..Frame::default()
        },
        Frame {
            heads: vec![head(129., 100., 65.)],
            ..Frame::default()
        },
        Frame {
            faces: vec![a(140., 0.5), b],
            ..Frame::default()
        },
        Frame::default(),
        Frame {
            heads: vec![head(140., 100., 50.)],
            cut: true,
            ..Frame::default()
        },
    ];
    let (_, calls, selected) = render_settled(&[1], &[], &frames, |_| ());
    assert_eq!(calls, [0, 1, 4, 5, 6, 8, 9]);
    let selected: Vec<Vec<_>> = selected
        .into_iter()
        .map(|frame| {
            frame
                .into_iter()
                .map(|(x, y)| (x.round() as i32, y.round() as i32))
                .collect()
        })
        .collect();
    assert_eq!(
        selected,
        [
            vec![],
            vec![(90, 100), (155, 100)],
            vec![(90, 100), (155, 100)],
            vec![(155, 100), (90, 100)],
            vec![(155, 100), (90, 100)],
            vec![(155, 100), (102, 100)],
            vec![(125, 100)],
            vec![(140, 100), (155, 100)],
            vec![],
            vec![],
        ]
    );
}

#[test]
fn a_lost_face_does_not_take_a_neighbours_or_a_passing_head() {
    let lost = face(90., 100., 28., 0.95);
    let neighbour = face(112., 100., 28., 0.95);
    let frames = [
        Frame {
            faces: vec![lost.clone(), neighbour.clone()],
            ..Frame::default()
        },
        // The visible neighbour's head also covers the lost face's place.
        Frame {
            faces: vec![neighbour],
            heads: vec![head(112., 100., 50.)],
            ..Frame::default()
        },
        Frame {
            faces: vec![lost],
            cut: true,
            ..Frame::default()
        },
        Frame {
            heads: vec![head(90., 100., 50.)],
            ..Frame::default()
        },
        // Someone much closer to the camera passes in front.
        Frame {
            heads: vec![head(95., 100., 110.)],
            ..Frame::default()
        },
    ];
    let (_, _, selected) = render_settled(&[0, 2], &[], &frames, |_| ());
    assert_eq!(
        selected,
        [
            vec![(90., 100.), (112., 100.)],
            vec![(90., 100.), (112., 100.)],
            vec![(112., 100.)],
            vec![(90., 100.)],
            vec![(90., 100.)],
            vec![(90., 100.)],
            vec![],
        ]
    );
}

#[test]
fn split_panes_move_and_keep_their_own_subject() {
    // A 16:9 split has less vertical room than the smoothing tolerance, so its
    // panes hold still even for visible faces. A 4:3 source leaves room to move.
    const SOURCE: (u32, u32) = (320, 240);
    let frames: Vec<_> = (0..56)
        .map(|i| {
            let travel = (i as f32 - 12.).clamp(0., 19.) * 4.5;
            let (top, bottom) = (120. - travel, 120. + travel);
            let mut frame = Frame {
                marks: vec![(65., top, 255), (242., bottom, 2)],
                ..Frame::default()
            };
            if (12..48).contains(&i) {
                frame.heads = vec![head(65., top, 44.), head(242., bottom, 44.)];
                if i % 2 == 0 {
                    frame.heads.reverse();
                }
            } else {
                frame.faces = vec![face(242., bottom, 24., 0.95), face(65., top, 24., 0.95)];
            }
            frame
        })
        .collect();
    let measure = |p: Picture<'_>| {
        let width = p.row(0).len();
        let pane = width * 8 / 9;
        let columns = width / 3..width * 3 / 5;
        let top = (0..pane)
            .filter(|&y| p.row(y)[columns.clone()].iter().any(|&v| v > 235))
            .count();
        let bottom = (pane..2 * pane)
            .filter(|&y| p.row(y)[columns.clone()].iter().any(|&v| v < 12))
            .count();
        (top, bottom)
    };
    let flags = &["--use-stack-crop"];
    let history = HistorySmoothingVideoProcessor::new();
    let simple = SimpleSmoothingVideoProcessor::new();
    let immediate = SimpleSmoothingVideoProcessor::new();
    for (mode, (pictures, _, _)) in [
        ("history", render_sized(SOURCE, history, WINDOW, flags, &frames, measure)),
        ("simple", render_sized(SOURCE, simple, WINDOW, flags, &frames, measure)),
        ("zero", render_sized(SOURCE, immediate, 0, flags, &frames, measure)),
    ] {
        for index in [0, 46, 55] {
            let (top, bottom) = pictures[index];
            assert!(
                top >= 6 && bottom >= 6,
                "{mode} frame {index}: {top} top rows, {bottom} bottom rows"
            );
        }
    }
}

#[test]
fn turning_away_preserves_dominance_and_admits_new_faces_normally() {
    let positions = [(72., 34.), (236., 24.)];
    let scenes: Vec<_> = [None, Some(0), None, Some(1)]
        .into_iter()
        .enumerate()
        .map(|(i, lost)| {
            let mut frame = Frame::default();
            for (person, (x, size)) in positions.into_iter().enumerate() {
                if lost == Some(person) {
                    frame.heads.push(head(x, 100., 64.));
                } else if i > 0 || person == 0 {
                    frame.faces.push(face(x, 100., size, 0.95));
                }
            }
            frame
        })
        .collect();
    let mut visible = scenes.clone();
    for (i, person) in [(1, 0), (3, 1)] {
        let (x, size) = positions[person];
        visible[i].faces.push(face(x, 100., size, 0.95));
    }
    let camera = |p: Picture<'_>| p.camera(SOURCE.0);
    let baseline = render_settled(&[0, 2], &[], &visible, camera).0;
    let candidate = render_settled(&[0, 2], &[], &scenes, camera).0;
    assert_eq!(candidate, baseline);
    let pane = |p: Picture<'_>| (p.row(40).to_vec(), p.row(200).to_vec());
    let baseline = render_settled(&[0, 2], &["--use-stack-crop"], &visible, pane).0;
    let candidate = render_settled(&[0, 2], &["--use-stack-crop"], &scenes, pane).0;
    assert_eq!(candidate, baseline, "new face should give the same layout");
}
