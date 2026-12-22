use super::render_tests::{Input, render_frames};
use crate::history_smoothing_video_processor::HistorySmoothingVideoProcessor;
use crate::simple_smoothing_video_processor::SimpleSmoothingVideoProcessor;

#[test]
fn edge_departure_recentres_immediate_modes() {
    for rate in [24_usize, 30, 60] {
        for (width, edge) in [(192, 4.), (240, 236.)] {
            let frames: Vec<_> = (0..3 * rate)
                .map(|i| {
                    if i < rate {
                        Input::subject(edge)
                    } else {
                        Input::empty()
                    }
                })
                .collect();
            for window in [0, rate] {
                let cameras = render_frames(
                    SimpleSmoothingVideoProcessor::new(),
                    (width, 108),
                    rate,
                    window,
                    &[],
                    &frames,
                    |p| (p.identity(), p.camera(width)),
                );
                let edge_crop = if edge < 10. {
                    40.5
                } else {
                    width as f32 - 40.5
                };
                for (i, (identity, camera)) in cameras.into_iter().enumerate() {
                    assert_eq!(identity, i);
                    let expected = if i < rate + rate.div_ceil(2) {
                        edge_crop
                    } else {
                        width as f32 / 2.
                    };
                    assert!(
                        (camera - expected).abs() < 2.,
                        "{rate} fps frame {i}: {camera} vs {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn edge_departure_pans_using_available_future() {
    for rate in [24_usize, 30, 60] {
        for window in [rate, rate.div_ceil(10)] {
            let frames: Vec<_> = (0..3 * rate + 4)
                .map(|i| {
                    if i < rate || i == 3 * rate {
                        Input::subject(4.)
                    } else {
                        Input::empty()
                    }
                })
                .collect();
            let cameras = render_frames(
                HistorySmoothingVideoProcessor::new(),
                (192, 108),
                rate,
                window,
                &[],
                &frames,
                |p| (p.identity(), p.camera(192)),
            );
            let start = rate + rate.div_ceil(2).saturating_sub(window);
            for (i, (identity, camera)) in cameras.into_iter().enumerate() {
                assert_eq!(identity, i);
                let elapsed = (i + 1).saturating_sub(start).min(rate);
                let expected = 40.5 + 55.5 * elapsed as f32 / rate as f32;
                assert!(
                    (camera - expected).abs() < 2.,
                    "{rate} fps, window {window}, frame {i}: {camera} vs {expected}"
                );
            }
        }
    }
}

#[test]
fn outward_motion_can_confirm_a_departure_before_the_box_touches() {
    for (width, direction) in [(192, -1.), (240, 1.)] {
        let rate = 30;
        let at = |inset: f32| {
            if direction < 0. {
                inset
            } else {
                width as f32 - inset
            }
        };
        let mut frames: Vec<_> = (0..rate).map(|_| Input::subject(at(28.))).collect();
        for inset in [26., 22., 18., 14., 10.] {
            let x = at(inset);
            frames.push(Input {
                boxes: Some(if inset == 18. {
                    vec![]
                } else {
                    vec![(x, 8.), (at(150.), 4.)]
                }),
                ..Input::subject(x)
            });
        }
        let loss = frames.len();
        frames.extend((0..rate * 2).map(|_| Input::empty()));
        for window in [0, rate] {
            let cameras = if window == 0 {
                render_frames(
                    SimpleSmoothingVideoProcessor::new(),
                    (width, 108),
                    rate,
                    window,
                    &[],
                    &frames,
                    |p| p.camera(width),
                )
            } else {
                render_frames(
                    HistorySmoothingVideoProcessor::new(),
                    (width, 108),
                    rate,
                    window,
                    &[],
                    &frames,
                    |p| p.camera(width),
                )
            };
            let edge = at(40.5);
            let centre = width as f32 / 2.;
            for (i, &camera) in cameras.iter().enumerate().skip(loss) {
                let fraction = if window == 0 {
                    f32::from(i >= loss + rate / 2)
                } else {
                    ((i - loss + 1) as f32 / rate as f32).min(1.)
                };
                let expected = edge + (centre - edge) * fraction;
                assert!(
                    (camera - expected).abs() < 2.,
                    "frame {i}: {camera} vs {expected}"
                );
            }
        }
    }
}

#[test]
fn short_edge_losses_do_not_accumulate_or_continue_past_a_cut() {
    let rate = 24;
    let mut frames: Vec<_> = (0..4 * rate)
        .map(|i| {
            if i % rate < rate / 2 + 1 {
                Input::subject(4.)
            } else {
                Input::empty()
            }
        })
        .collect();
    let cut = frames.len();
    frames.push(Input {
        cut: true,
        ..Input::empty()
    });
    for window in [0, rate] {
        let cameras = render_frames(
            HistorySmoothingVideoProcessor::new(),
            (192, 108),
            rate,
            window,
            &[],
            &frames,
            |p| p.camera(192),
        );
        for (i, camera) in cameras.into_iter().enumerate() {
            let expected = if i < cut { 40.5 } else { 96. };
            assert!(
                (camera - expected).abs() < 2.,
                "frame {i}: {camera} vs {expected}"
            );
        }
    }
    let cameras = render_frames(
        SimpleSmoothingVideoProcessor::new(),
        (192, 108),
        rate,
        rate,
        &[],
        &frames[..cut],
        |p| p.camera(192),
    );
    assert!(cameras.into_iter().all(|camera| (camera - 40.5).abs() < 2.));
}

#[test]
fn departure_pan_handles_a_return_and_an_incomplete_eof() {
    let rate = 30;
    let loss = rate;
    let returned = loss + 22;
    let mut frames: Vec<_> = (0..returned)
        .map(|i| {
            if i < loss {
                Input::subject(4.)
            } else {
                Input::empty()
            }
        })
        .collect();
    let cameras = |frames: &[Input]| {
        render_frames(
            HistorySmoothingVideoProcessor::new(),
            (192, 108),
            rate,
            3,
            &[],
            frames,
            |p| (p.identity(), p.camera(192)),
        )
    };
    for (i, (identity, camera)) in cameras(&frames).into_iter().enumerate() {
        assert_eq!(identity, i);
        let elapsed = (i + 1).saturating_sub(loss + rate / 2 - 3);
        assert!((camera - (40.5 + 55.5 * elapsed as f32 / 30.)).abs() < 2.);
    }
    frames.extend((0..40).map(|_| Input::subject(4.)));
    let positions = cameras(&frames);
    let peak = positions.iter().map(|p| p.1).fold(0., f32::max);
    assert!((55.0..80.0).contains(&peak), "{peak}");
    assert!((positions.last().unwrap().1 - 40.5).abs() < 2.);
    for (i, pair) in positions.windows(2).enumerate() {
        assert_eq!(pair[1].0, i + 1);
        assert!(
            (pair[1].1 - pair[0].1).abs() < 7.,
            "jump at frame {}",
            i + 1
        );
    }
}

#[test]
fn a_group_framed_at_the_edge_holds_through_loss() {
    let frames: Vec<_> = (0..72)
        .map(|i| {
            if i < 24 {
                Input {
                    centres: vec![4., 54.],
                    ..Input::empty()
                }
            } else {
                Input::empty()
            }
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
    assert!(cameras.into_iter().all(|camera| (camera - 40.5).abs() < 2.));
}

#[test]
fn confirmed_return_before_half_a_second_cancels_the_queued_departure() {
    let rate = 30;
    let return_frame = rate + rate / 2 - 3;
    let frames: Vec<_> = (0..return_frame + 2 * rate)
        .map(|i| {
            if i < rate {
                Input::subject(4.)
            } else if i < return_frame {
                Input::empty()
            } else {
                Input::subject(151.)
            }
        })
        .collect();
    let cameras = render_frames(
        HistorySmoothingVideoProcessor::new(),
        (192, 108),
        rate,
        rate,
        &[],
        &frames,
        |p| p.camera(192),
    );
    for (i, &camera) in cameras[..return_frame].iter().enumerate() {
        assert!(
            (camera - 40.5).abs() < 2.,
            "departed before the return on frame {i}: {camera}"
        );
    }
    assert!(cameras[return_frame] > 42.5);
    assert!((cameras.last().unwrap() - 151.).abs() < 2.);
}
