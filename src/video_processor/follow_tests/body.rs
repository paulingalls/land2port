use super::*;

pub(super) fn person(left: f32, top: f32, right: f32, bottom: f32) -> Hbb {
    Hbb::default()
        .with_xyxy(left, top, right, bottom)
        .with_name("body")
}

fn moving_body(index: usize) -> Frame {
    let x = 70. + (index as f32 - 12.).clamp(0., 35.) * 4.;
    let mut frame = Frame {
        marks: vec![(x, 95., 255)],
        ..Frame::default()
    };
    if index < 12 {
        frame.faces.push(face(x, 80., 24., 0.95));
    } else {
        frame.bodies.push(person(x - 34., 93., x + 34., 173.));
    }
    frame
}

#[test]
fn the_crop_follows_the_body_and_returns_to_the_head_and_the_face() {
    for (direct_face, head_without_body) in [(false, false), (true, false), (false, true)] {
        let frames: Vec<_> = (0..90)
            .map(|i| {
                let mut frame = moving_body(i);
                if i >= 58 {
                    let x = if i >= 78 { 252. } else { 236. };
                    frame.marks = vec![(x, 95., 255)];
                    frame.bodies = vec![person(175., 55., 255., 173.)];
                    if direct_face || i >= 78 {
                        frame.faces.push(face(x, 80., 24., 0.95));
                    } else {
                        let head_x = if head_without_body {
                            x.min(218. + (i - 57) as f32 * 6.)
                        } else {
                            x
                        };
                        frame.heads.push(head(head_x, 80., 28.));
                    }
                }
                if head_without_body && i == 57 {
                    frame.bodies.clear();
                    frame.heads.push(head(218., 80., 28.));
                }
                if i >= 86 {
                    frame.faces.clear();
                    frame.cut = i == 86;
                }
                frame
            })
            .collect();
        let measure = |p: Picture<'_>| {
            let width = p.row(0).len();
            let visible = (0..width * 16 / 9).any(|y| p.row(y).iter().any(|&v| v > 235));
            (p.camera(SOURCE.0), visible)
        };
        let modes = [
            render(
                HistorySmoothingVideoProcessor::new(),
                WINDOW,
                &[],
                &frames,
                measure,
            ),
            render(
                SimpleSmoothingVideoProcessor::new(),
                WINDOW,
                &[],
                &frames,
                measure,
            ),
            render(
                SimpleSmoothingVideoProcessor::new(),
                0,
                &[],
                &frames,
                measure,
            ),
        ];
        for (pictures, calls, selected) in modes {
            for (i, x) in [(56, 210.), (76, 236.), (84, 252.)] {
                // Half a head for the handoff, plus the simple smoother's 24 pixels.
                assert!(
                    pictures[i].1 && (pictures[i].0 - x).abs() < 38.,
                    "frame {i}: {:?}",
                    pictures[i]
                );
            }
            assert!(selected[..86].iter().all(|frame| frame.len() == 1));
            // The head takes over from x=210 with the smallest move onto its box.
            if head_without_body {
                assert_eq!(selected[57], vec![(210., 80.)]);
            } else {
                assert_eq!(selected[58], vec![(if direct_face { 236. } else { 222. }, 80.)]);
            }
            assert!(selected[86..].iter().all(Vec::is_empty));
            assert_eq!(&calls[calls.partition_point(|&i| i < 86)..], [86, 87, 88, 89]);
        }
    }
}

#[test]
fn a_stretched_limb_does_not_pan() {
    let frames: Vec<_> = (0..100)
        .map(|i| {
            let mut frame = moving_body(i);
            if (60..75).contains(&i) {
                frame.bodies = vec![person(126., 93., 244., 173.)];
            } else if (80..95).contains(&i) {
                frame.bodies = vec![person(176., 93., 294., 173.)];
            }
            frame
        })
        .collect();
    let (camera, _, selected) =
        render(SimpleSmoothingVideoProcessor::new(), 0, &[], &frames, |p| {
            p.camera(SOURCE.0)
        });
    for (i, &x) in camera.iter().enumerate().skip(55) {
        assert!((x - 210.).abs() < 3., "frame {i}: {x}, {:?}", selected[i]);
    }
}

#[test]
fn a_walking_body_keeps_the_crop_when_its_edges_take_turns() {
    let frames: Vec<_> = (0..60)
        .map(|i| {
            let mut frame = moving_body(i);
            if i >= 12 {
                let step = (i - 12).min(35);
                let left = 36. + (step / 2 * 8) as f32;
                let right = 104. + (step.div_ceil(2) * 8) as f32;
                frame.bodies = vec![person(left, 93., right, 173.)];
            }
            frame
        })
        .collect();
    let (_, _, selected) = render(
        SimpleSmoothingVideoProcessor::new(),
        0,
        &[],
        &frames,
        |_| (),
    );
    assert!((selected[59][0].0 - 210.).abs() < 9., "{:?}", selected[59]);
}

#[test]
fn a_crossing_body_does_not_take_the_crop() {
    for reverse in [false, true] {
        let frames: Vec<_> = (0..95)
            .map(|i| {
                let mut frame = moving_body(i);
                if (56..62).contains(&i) {
                    let offset = if reverse { -30. } else { 30. };
                    let x = 210. + offset;
                    frame.bodies.push(person(x - 34., 93., x + 34., 173.));
                    if reverse {
                        frame.bodies.reverse();
                    }
                } else if i >= 62 {
                    let x = 210. + if reverse { -1. } else { 1. } * (i - 62) as f32 * 2.5;
                    frame.bodies = vec![person(x - 34., 93., x + 34., 173.)];
                }
                frame
            })
            .collect();
        let (camera, _, selected) =
            render(SimpleSmoothingVideoProcessor::new(), 0, &[], &frames, |p| {
                p.camera(SOURCE.0)
            });
        for &x in &camera[55..] {
            assert!((x - 210.).abs() < 3., "{x}");
        }
        assert!(selected[56..].iter().all(Vec::is_empty));
    }
}

#[test]
fn losing_the_body_at_the_edge_recentres() {
    for right in [false, true] {
        let mirror = |x: f32| if right { 320. - x } else { x };
        let frames: Vec<_> = (0..125)
            .map(|i| {
                let mut frame = Frame::default();
                let x = 118. - (i as f32 - 12.).clamp(0., 76.) * 2.;
                if i < 12 {
                    frame.faces.push(face(mirror(x), 80., 24., 0.95));
                } else if i < 88 {
                    let a = mirror((x - 34.).max(0.));
                    let b = mirror(x + 34.);
                    frame.bodies.push(person(a.min(b), 93., a.max(b), 173.));
                } else {
                    frame.bodies.push(person(140., 93., 210., 173.));
                }
                frame
            })
            .collect();
        let measure = |p: Picture<'_>| p.camera(SOURCE.0);
        for (camera, _, selected) in [
            render(
                HistorySmoothingVideoProcessor::new(),
                WINDOW,
                &[],
                &frames,
                measure,
            ),
            render(
                SimpleSmoothingVideoProcessor::new(),
                WINDOW,
                &[],
                &frames,
                measure,
            ),
            render(
                SimpleSmoothingVideoProcessor::new(),
                0,
                &[],
                &frames,
                measure,
            ),
        ] {
            assert!(
                camera[50..88].iter().any(|x| (x - mirror(67.5)).abs() < 6.),
                "edge: {:?}",
                &camera[65..88]
            );
            assert!(
                (camera[124] - 160.).abs() < 4.,
                "centre: {}, {:?}",
                camera[124],
                selected[84..90].to_vec()
            );
        }
    }
}

#[test]
fn each_pane_follows_its_own_body() {
    let source = (320, 240);
    let frames: Vec<_> = (0..56)
        .map(|i| {
            let travel = (i as f32 - 12.).clamp(0., 19.) * 4.5;
            let top = 120. - travel;
            let bottom = 120. + travel;
            let mut frame = Frame {
                marks: vec![(65., top, 255), (242., bottom, 2)],
                ..Frame::default()
            };
            if i < 12 {
                frame.faces = vec![face(65., top, 24., 0.95), face(242., bottom, 24., 0.95)];
            } else {
                frame.bodies = vec![
                    person(32., top + 8., 98., top + 35.),
                    person(209., bottom + 8., 275., bottom + 35.),
                ];
                if i % 2 == 0 {
                    frame.bodies.reverse();
                }
            }
            frame
        })
        .collect();
    let measure = |p: Picture<'_>| {
        let width = p.row(0).len();
        let pane = width * 8 / 9;
        let columns = width / 3..width * 3 / 5;
        let top = (0..pane).any(|y| p.row(y)[columns.clone()].iter().any(|&v| v > 235));
        let bottom = (pane..2 * pane).any(|y| p.row(y)[columns.clone()].iter().any(|&v| v < 12));
        top && bottom
    };
    let flags = &["--use-stack-crop"];
    for (pictures, _, _) in [
        render_sized(
            source,
            HistorySmoothingVideoProcessor::new(),
            WINDOW,
            flags,
            &frames,
            measure,
        ),
        render_sized(
            source,
            SimpleSmoothingVideoProcessor::new(),
            WINDOW,
            flags,
            &frames,
            measure,
        ),
        render_sized(
            source,
            SimpleSmoothingVideoProcessor::new(),
            0,
            flags,
            &frames,
            measure,
        ),
    ] {
        assert!(pictures[46] && pictures[55]);
    }
}

#[test]
fn a_body_already_supporting_another_head_cannot_carry_the_missing_face() {
    let frames = [
        Frame {
            faces: vec![face(70., 80., 24., 0.95), face(105., 80., 24., 0.95)],
            ..Frame::default()
        },
        Frame {
            heads: vec![head(105., 80., 28.)],
            bodies: vec![person(65., 65., 135., 173.), person(95., 65., 155., 173.)],
            ..Frame::default()
        },
    ];
    let (_, _, selected) = render_settled(&[0], &[], &frames, |_| ());
    assert_eq!(selected[2], vec![(105., 80.)]);
}

#[test]
fn a_body_showing_an_unfollowed_head_cannot_carry_the_missing_face() {
    let frames = [
        Frame {
            faces: vec![face(100., 80., 24., 0.95)],
            ..Frame::default()
        },
        Frame {
            heads: vec![head(118., 40., 28.)],
            bodies: vec![person(76., 25., 144., 173.)],
            ..Frame::default()
        },
    ];
    let (_, _, selected) = render_settled(&[0], &[], &frames, |_| ());
    assert!(selected[2].is_empty(), "{:?}", selected[2]);
}

#[test]
fn body_and_head_claims_keep_their_subject() {
    let opening = Frame {
        faces: vec![face(100., 80., 24., 0.95)],
        ..Frame::default()
    };
    let bodies = |bodies| Frame { bodies, ..Frame::default() };
    let torso = |x: f32| person(x - 34., 93., x + 34., 173.);
    let mut crossing = vec![opening.clone(), bodies(vec![torso(100.)])];
    crossing.extend([108., 118., 128., 138.].map(|x| Frame {
        heads: vec![head(x, 76., 20.)],
        bodies: vec![torso(100.), person(x - 13., 70., x + 13., 150.)],
        ..Frame::default()
    }));

    for (scene, frames, expected) in [
        ("crossing head", crossing, vec![vec![100.]; 6]),
        (
            "body after a miss",
            vec![opening.clone(), bodies(vec![torso(100.)]), Frame::default(), bodies(vec![torso(112.)])],
            vec![vec![100.], vec![100.], vec![], vec![]],
        ),
        (
            "two people claim one body",
            vec![
                Frame {
                    faces: vec![face(90., 80., 24., 0.95), face(115., 80., 24., 0.95)],
                    ..Frame::default()
                },
                bodies(vec![person(60., 65., 145., 173.)]),
            ],
            vec![vec![90., 115.], vec![]],
        ),
        (
            "body with too little overlap",
            vec![opening.clone(), bodies(vec![torso(100.)]), bodies(vec![torso(130.)])],
            vec![vec![100.], vec![100.], vec![]],
        ),
        (
            "head below expected position",
            vec![
                Frame { faces: vec![face(90., 100., 28., 0.95)], ..Frame::default() },
                Frame { heads: vec![head(92., 145., 50.)], ..Frame::default() },
            ],
            vec![vec![90.], vec![]],
        ),
        (
            "head shared by two bodies",
            vec![
                opening.clone(),
                bodies(vec![person(66., 60., 134., 173.)]),
                Frame {
                    heads: vec![head(122., 75., 28.)],
                    bodies: vec![person(66., 60., 134., 173.), person(110., 60., 150., 100.)],
                    ..Frame::default()
                },
            ],
            vec![vec![100.]; 3],
        ),
        (
            "returning head too large",
            vec![
                opening,
                Frame {
                    heads: vec![head(100., 80., 28.)],
                    bodies: vec![person(66., 60., 154., 173.)],
                    ..Frame::default()
                },
                bodies(vec![person(66., 60., 154., 173.)]),
                Frame {
                    heads: vec![head(118., 90., 60.)],
                    bodies: vec![person(66., 60., 154., 173.)],
                    ..Frame::default()
                },
            ],
            vec![vec![100.]; 4],
        ),
    ] {
        let (_, _, selected) = render_settled(&[0], &["--use-stack-crop"], &frames, |_| ());
        let centres: Vec<Vec<_>> = selected[1..]
            .iter()
            .map(|frame| frame.iter().map(|&(x, _)| x).collect())
            .collect();
        assert_eq!(centres, expected, "{scene}");
    }
}

#[test]
fn joint_inference_stops_when_a_face_returns_to_its_body() {
    let face_at = |x| Frame { faces: vec![face(x, 80., 24., 0.95)], ..Frame::default() };
    let body = person(66., 60., 134., 173.);
    let frames = [
        face_at(100.),
        Frame { bodies: vec![body.clone()], ..Frame::default() },
        Frame { bodies: vec![body], ..face_at(131.) },
        face_at(131.),
        face_at(131.),
    ];
    let (_, calls, _) = render_settled(&[0], &[], &frames, |_| ());
    assert_eq!(calls, [0, 2, 3]);
}

#[test]
fn a_face_seen_once_is_not_carried_by_a_head_or_body() {
    let support = [
        Frame {
            heads: vec![head(100., 80., 28.)],
            ..Frame::default()
        },
        Frame {
            bodies: vec![person(66., 60., 134., 173.)],
            ..Frame::default()
        },
    ];
    for frame in support {
        let mut frames = vec![frame; 4];
        frames[0].faces = vec![face(100., 80., 24., 0.95)];
        let simple = SimpleSmoothingVideoProcessor::new();
        let (_, _, selected) = render(simple, 0, &[], &frames, |_| ());
        assert_eq!(selected[0].len(), 1);
        assert!(selected[1..].iter().all(Vec::is_empty), "{selected:?}");
    }
}
