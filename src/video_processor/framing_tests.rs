use super::VideoProcessor;
use super::render_tests::{Input, render_frames};
use crate::history_smoothing_video_processor::HistorySmoothingVideoProcessor;
use crate::simple_smoothing_video_processor::SimpleSmoothingVideoProcessor;

const SOURCE: (u32, u32) = (192, 108);
const LEFT: f32 = 41.;
const RIGHT: f32 = 151.;
const MIDDLE: f32 = 96.;
const WINDOW: usize = 8;

fn near(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 2.,
        "camera at {actual}, expected {expected}"
    );
}

#[test]
fn loss_holds_subject_until_new_shot() {
    fn check(processor: impl VideoProcessor, window: usize) {
        let mut frames = Vec::new();
        frames.extend((0..12).map(|_| Input::empty()));
        frames.extend((0..16).map(|_| Input::subject(LEFT)));
        frames.extend((0..16).map(|_| Input::empty()));
        frames.extend((0..16).map(|_| Input::subject(184.)));
        frames.extend((0..16).map(|_| Input::empty()));
        frames.push(Input {
            cut: true,
            ..Input::empty()
        });
        frames.extend((0..11).map(|_| Input::empty()));
        frames.extend((0..16).map(|_| Input::subject(LEFT)));
        frames.extend((0..16).map(|_| Input::empty()));
        let pictures = render_frames(processor, SOURCE, 24, window, &[], &frames, |p| {
            (p.camera(SOURCE.0), p.identity())
        });
        let identities: Vec<_> = pictures.iter().map(|&(_, id)| id).collect();
        assert_eq!(identities, (0..frames.len()).collect::<Vec<_>>());
        near(pictures[0].0, MIDDLE);
        near(pictures[76].0, MIDDLE);
        for &(camera, _) in &pictures[28..44] {
            near(camera, LEFT);
        }
        for &(camera, _) in &pictures[60..76] {
            near(camera, RIGHT);
        }
        for &(camera, _) in &pictures[104..] {
            near(camera, LEFT);
        }
    }
    check(HistorySmoothingVideoProcessor::new(), WINDOW);
    check(SimpleSmoothingVideoProcessor::new(), WINDOW);
    check(SimpleSmoothingVideoProcessor::new(), 0);
}

#[test]
fn graphic_during_loss_preserves_full_frame() {
    fn check(processor: impl VideoProcessor, window: usize, prioritize_text: bool) {
        // OCR is outside this boundary, so only text priority changes the result here.
        let flags = if prioritize_text {
            &["--prioritize-text"][..]
        } else {
            &[]
        };
        let mut frames: Vec<_> = (0..12).map(|_| Input::subject(LEFT)).collect();
        frames.extend((0..12).map(|_| Input {
            graphic: true,
            ..if prioritize_text {
                Input::subject(RIGHT)
            } else {
                Input::empty()
            }
        }));
        frames.extend((0..12).map(|_| Input::empty()));
        frames.extend((0..12).map(|_| Input::subject(LEFT)));
        let pictures = render_frames(processor, SOURCE, 24, window, flags, &frames, |p| {
            (p.camera(SOURCE.0), p.row(99)[54], p.row(68)[102])
        });
        let (_, lower, right) = pictures[20];
        assert!(
            lower < 10 && right > 180,
            "graphic clipped or scaled as Single: {lower}, {right}"
        );
        for &(camera, _, _) in &pictures[28..36] {
            near(camera, LEFT);
        }
    }
    for prioritize_text in [false, true] {
        check(
            HistorySmoothingVideoProcessor::new(),
            WINDOW,
            prioritize_text,
        );
        check(
            SimpleSmoothingVideoProcessor::new(),
            WINDOW,
            prioritize_text,
        );
        check(SimpleSmoothingVideoProcessor::new(), 0, prioritize_text);
    }
}

#[test]
fn steady_motion_stays_visible_with_a_monotone_pan() {
    for (rate, source, travel, window, reverse, gap) in [
        (24_usize, SOURCE, 18, 24, false, false),
        (24, SOURCE, 18, 4, false, true),
        (30, (160, 96), 60, 6, true, false),
        (60, SOURCE, 120, 60, false, false),
    ] {
        let extent = source.0 as f32;
        let start = extent * if reverse { 0.9 } else { 0.1 };
        let end = extent - start;
        let step = (end - start) / travel as f32;
        let lead = rate;
        let frames: Vec<_> = (0..lead + travel + rate)
            .map(|i| {
                let mut frame = Input::subject(start + step * i.saturating_sub(lead).min(travel) as f32);
                if gap && i == lead + 8 {
                    frame.boxes = Some(vec![]);
                }
                frame
            })
            .collect();
        let pictures = render_frames(
            HistorySmoothingVideoProcessor::new(),
            source,
            rate,
            window,
            &[],
            &frames,
            |p| (p.camera(source.0), p.shows_subject()),
        );
        for (i, &(camera, visible)) in pictures.iter().enumerate() {
            let x = frames[i].centres[0];
            assert!(
                visible && (camera - x).abs() <= source.1 as f32 * 0.375 + 1.,
                "{rate} fps, frame {i}: subject at {x} missing from crop centred at {camera}"
            );
        }
        for (i, pair) in pictures.windows(2).enumerate() {
            let advance = (pair[1].0 - pair[0].0) * step.signum();
            // The ruler is sampled after whole-pixel cropping and lossy encoding.
            assert!(
                (-1.5..=2. * step.abs() + 1.5).contains(&advance),
                "{rate} fps, frame {i}: crop advances {advance}, subject step {step}"
            );
        }
        let half_crop = source.1 as f32 * 0.375;
        let destination = end.clamp(half_crop, extent - half_crop);
        for &(camera, _) in &pictures[pictures.len() - rate / 4..] {
            near(camera, destination);
        }
    }
}

#[test]
fn a_stray_ahead_of_a_moving_subject_is_not_its_next_position() {
    let frames: Vec<_> = (0_u32..60)
        .map(|i| {
            let x = LEFT + 8. * i.saturating_sub(24).min(28) as f32;
            Input {
                boxes: match i {
                    32..=34 => Some(vec![]),
                    35 => Some(vec![(300., 8.)]),
                    _ => None,
                },
                ..Input::subject(x)
            }
        })
        .collect();
    let visible = render_frames(
        HistorySmoothingVideoProcessor::new(),
        (320, 108),
        24,
        4,
        &[],
        &frames,
        |p| p.shows_subject(),
    );
    for (i, visible) in visible.into_iter().enumerate() {
        assert!(visible, "subject left the crop on frame {i}");
    }
}

#[test]
fn an_interrupted_pan_ends_at_the_last_confirmed_subject() {
    let cameras = |rate, frames: &[Input]| {
        render_frames(
            HistorySmoothingVideoProcessor::new(),
            SOURCE,
            rate,
            4,
            &[],
            frames,
            |p| p.camera(SOURCE.0),
        )
    };
    let step = (RIGHT - LEFT) / 15.;
    let mut lost: Vec<_> = (0_u32..28)
        .map(|i| Input::subject(LEFT + step * i.saturating_sub(12) as f32))
        .collect();
    lost.extend((0..11).map(|_| Input::empty()));
    near(*cameras(24, &lost).last().unwrap(), RIGHT);

    let mut graphic: Vec<_> = (0..12).map(|_| Input::subject(LEFT)).collect();
    graphic.extend((0..15).map(|_| Input::subject(RIGHT)));
    graphic.extend((0..12).map(|_| Input {
        graphic: true,
        ..Input::empty()
    }));
    graphic.extend((0..12).map(|_| Input::subject(RIGHT)));
    for &camera in &cameras(60, &graphic)[39..] {
        near(camera, RIGHT);
    }
}

#[test]
fn reacquisition_takes_time_without_a_single_frame_snap() {
    for (rate, window) in [(24_usize, 24), (24, 6), (30, 4), (60, 1)] {
        for short_tail in [false, true] {
            let return_frame = rate * 2;
            let tail = if short_tail { rate.div_ceil(4) + 2 } else { rate * 2 };
            let frames: Vec<_> = (0..return_frame + tail)
                .map(|i| {
                    if i < rate {
                        Input::subject(LEFT)
                    } else if i < return_frame {
                        Input::empty()
                    } else {
                        Input::subject(RIGHT)
                    }
                })
                .collect();
            let cameras = render_frames(
                HistorySmoothingVideoProcessor::new(),
                SOURCE,
                rate,
                window,
                &[],
                &frames,
                |p| p.camera(SOURCE.0),
            );
            for &camera in &cameras[rate..return_frame] {
                near(camera, LEFT);
            }
            if window >= rate.div_ceil(4) && !short_tail {
                for (i, &camera) in cameras[return_frame..return_frame + window].iter().enumerate() {
                    near(camera, LEFT + (RIGHT - LEFT) * (i + 1) as f32 / (window + 1) as f32);
                }
            }
            let departed = cameras
                .iter()
                .position(|&x| x > LEFT + 2.)
                .expect("camera stayed still");
            assert!(
                cameras[departed] < RIGHT - 2.,
                "{rate} fps snapped on frame {departed}"
            );
            let arrived = cameras.iter().position(|&x| x >= RIGHT - 2.);
            if short_tail && window < rate / 4 {
                assert!(arrived.is_none(), "{rate} fps finished a pan early at EOF");
            } else if !short_tail {
                let arrived = arrived.expect("camera did not reach the returning subject");
                assert!(
                    (arrived + 1 - departed) * 4 >= rate,
                    "{rate} fps arrived in {} intervals",
                    arrived + 1 - departed
                );
                assert!(
                    arrived + 1 - departed >= window,
                    "{rate} fps left look-ahead unused: {} of {window} intervals",
                    arrived + 1 - departed
                );
                near(*cameras.last().unwrap(), RIGHT);
            }
        }
    }
}

#[test]
fn quiet_subject_and_isolated_outlier_do_not_move_camera() {
    // Movement just inside the deadband must outlast the look-ahead to tempt a pan.
    let mut frames: Vec<_> = (0..30)
        .map(|i| Input::subject(LEFT + 3. * (i % 5) as f32))
        .collect();
    frames.extend((0..110).map(|i| match i {
        0 | 16..=27 => Input::subject(LEFT),
        1..=15 => Input::subject(LEFT + (i % 5) as f32),
        28 | 45 | 62 => Input::subject(RIGHT),
        109 => Input {
            boxes: Some(vec![(110., 90.)]),
            ..Input::subject(110.)
        },
        29..=40 | 46..=56 | 63..=97 => Input::empty(),
        _ => Input::subject(LEFT),
    }));
    let cameras = render_frames(
        HistorySmoothingVideoProcessor::new(),
        SOURCE,
        30,
        20,
        &[],
        &frames,
        |p| p.camera(SOURCE.0),
    );
    for camera in cameras {
        near(camera, LEFT);
    }

    let frames: Vec<_> = (0_u32..90)
        .map(|i| {
            if i == 45 {
                Input::subject(LEFT)
            } else {
                Input::subject(LEFT + 2. * i.saturating_sub(15_u32).min(55) as f32)
            }
        })
        .collect();
    let cameras = render_frames(
        HistorySmoothingVideoProcessor::new(),
        SOURCE,
        30,
        20,
        &[],
        &frames,
        |p| p.camera(SOURCE.0),
    );
    for pair in cameras.windows(2) {
        assert!((-1.5..=5.5).contains(&(pair[1] - pair[0])), "{pair:?}");
    }
    near(*cameras.last().unwrap(), RIGHT);
}

#[test]
fn loss_holds_the_selected_layout() {
    for (stack, flags) in [
        (true, &["--use-stack-crop"][..]),
        (true, &["--use-stack-crop", "--keep-text"][..]),
        (false, &[][..]),
    ] {
        for (history, window) in [(true, WINDOW), (false, WINDOW), (false, 0)] {
            let left = if stack { 4. } else { LEFT };
            let mut frames: Vec<_> = (0..12)
                .map(|_| Input {
                    centres: vec![left, RIGHT],
                    ..Input::empty()
                })
                .collect();
            frames.extend((0..8).map(|_| Input::empty()));
            if history {
                frames.push(Input::subject(left));
            }
            frames.extend((0..52).map(|_| Input::empty()));
            let graphic = frames.len();
            if stack {
                frames.extend((0..12).map(|_| Input {
                    graphic: true,
                    ..Input::empty()
                }));
                frames.extend((0..12).map(|_| Input::empty()));
            }

            let measure = |p: super::render_tests::Picture<'_>| (p.row(72)[54], p.row(168)[54]);
            let panes = if history {
                render_frames(HistorySmoothingVideoProcessor::new(), SOURCE, 24, window,
                    flags, &frames, measure)
            } else {
                render_frames(SimpleSmoothingVideoProcessor::new(), SOURCE, 24, window,
                    flags, &frames, measure)
            };
            let held = panes[12..graphic]
                .iter()
                .chain(panes.iter().skip(graphic + 12));
            for &(top, bottom) in held {
                if stack {
                    assert!(
                        top < 95 && bottom > 145,
                        "expected left and right panes: {top}, {bottom}"
                    );
                } else {
                    assert!(
                        top.abs_diff(panes[11].0) <= 3,
                        "single target moved after loss"
                    );
                    assert!(
                        bottom < 10,
                        "single crop should have a black lower border: {bottom}"
                    );
                }
            }
        }
    }
}

#[test]
fn repeated_panes_are_replaced_before_smoothing_and_detection_loss() {
    fn check(processor: impl VideoProcessor, window: usize) {
        let mut frames: Vec<_> = (0..12)
            .map(|_| Input {
                centres: vec![100.],
                boxes: Some(vec![(55., 10.), (100., 20.), (135., 8.)]),
                ..Input::empty()
            })
            .collect();
        frames.extend((0..52).map(|_| Input::empty()));
        let pictures = render_frames(
            processor,
            SOURCE,
            24,
            window,
            &["--use-stack-crop"],
            &frames,
            |p| {
                (
                    p.row(168)[54],
                    p.camera(SOURCE.0),
                    p.shows_subject(),
                    p.identity(),
                )
            },
        );

        for (index, &(border, camera, shows_subject, _)) in pictures.iter().enumerate() {
            assert!(
                border < 10,
                "window {window}, frame {index}, lower border luma {border}"
            );
            near(camera, 100.);
            if index < 12 {
                assert!(shows_subject, "largest face missing at frame {index}");
            }
        }
        let identities: Vec<_> = pictures.iter().map(|&(_, _, _, id)| id).collect();
        assert_eq!(identities, (0..frames.len()).collect::<Vec<_>>());
    }

    check(HistorySmoothingVideoProcessor::new(), WINDOW);
    check(SimpleSmoothingVideoProcessor::new(), WINDOW);
    check(SimpleSmoothingVideoProcessor::new(), 0);
}

mod three_heads;

#[test]
fn a_bystander_cannot_slow_the_pan_until_it_loses_the_subject() {
    // The subject hurries across, then goes undetected. A second person enters
    // the subject's crop so late that no steady pan can show both throughout.
    let path = [64., 74., 86., 102., 117., 136., 146., 154., 158., 160.];
    let frames: Vec<_> = (0..32)
        .map(|i| {
            let subject = path[i.min(path.len() - 1)];
            let mut boxes = Vec::new();
            if i < 18 {
                boxes.push((subject, 40.));
            }
            if i == 5 {
                boxes.push((172., 11.));
            }
            Input {
                boxes: Some(boxes),
                ..Input::subject(subject)
            }
        })
        .collect();
    let render = |flags: &[&str]| {
        let history = HistorySmoothingVideoProcessor::new();
        render_frames(history, SOURCE, 25, 25, flags, &frames, |p| {
            (p.camera(SOURCE.0), p.shows_subject())
        })
    };
    let missing = |pictures: &[(f32, bool)]| pictures.iter().filter(|(_, shown)| !shown).count();
    assert_eq!(missing(&render(&["--no-follow"])), 12, "--no-follow must pan as 0.5.0 did");
    let pictures = render(&[]);
    let lost = missing(&pictures);
    let cameras: Vec<_> = pictures.iter().map(|&(camera, _)| camera).collect();
    assert_eq!(lost, 0, "subject lost for {lost} frames: {cameras:?}");
    let step = cameras
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0., f32::max);
    assert!(step < 20., "camera moved {step} pixels in one frame");
}
