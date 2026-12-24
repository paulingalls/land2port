use super::*;

fn marked(x: f32, other: Option<f32>) -> Frame {
    let mut frame = Frame {
        faces: vec![face(x, 135., 28., 0.95)],
        marks: vec![(x - 14., 128., 250), (x, 142., 250), (x + 14., 156., 250)],
        ..Frame::default()
    };
    if let Some(x) = other {
        frame.faces.push(face(x, 135., 28., 0.95));
    }
    frame
}

fn camera(picture: Picture<'_>) -> (f32, bool, [bool; 3]) {
    let split = picture.row(100).iter().zip(picture.row(175)).any(|(a, b)| a.abs_diff(*b) > 20);
    let marks = [128, 142, 156].map(|y| {
        picture.row(20 + y * 180 / 134).iter().any(|&luma| luma > 235)
    });
    (picture.camera(SOURCE.0), split, marks)
}

#[test]
fn a_refused_split_pans_with_the_person_already_in_view() {
    let frames: Vec<_> = (0_usize..50)
        .map(|i| {
            let x = 65. + 4. * i.saturating_sub(15).min(22) as f32;
            marked(x, (15..37).contains(&i).then_some(288.))
        })
        .collect();
    let pictures = render(
        HistorySmoothingVideoProcessor::new(), WINDOW, &["--use-stack-crop"], &frames, camera,
    ).0;
    for (i, &(_, split, marks)) in pictures.iter().enumerate() {
        assert!(!split, "split at frame {i}");
        assert_eq!(marks, [true; 3], "face at frame {i}");
    }
    assert!(pictures[22].0 > pictures[15].0 + 10.);
    assert!(pictures[30].0 > pictures[22].0 + 10.);
}

#[test]
fn a_refused_split_traces_the_continuing_face_back_through_the_queue() {
    for length in [7, 24] {
        let frames: Vec<_> = (0..16 + length + 12)
            .map(|i: usize| {
                if i < 16 {
                    return marked(150., None);
                }
                let travel = if length > WINDOW { 4. * (i - 16).min(length) as f32 } else { 0. };
                marked(209. - travel, (i < 16 + length).then_some(92. - travel))
            })
            .collect();
        let pictures = render(
            HistorySmoothingVideoProcessor::new(), WINDOW, &["--use-stack-crop"], &frames, camera,
        ).0;
        // The opening crop favours the left face. For the longer run, a direct
        // match from the continuation would favour it for the whole first window.
        assert!(pictures[20].0 > 160., "length {length}: camera {}", pictures[20].0);
        assert!(!pictures[20].1);
        assert_eq!(pictures[20].2, [true; 3]);
    }
}

#[test]
fn a_refused_split_without_a_continuation_follows_forward_until_the_shot_ends() {
    for cut in [false, true] {
        let end = 62;
        let frames: Vec<_> = (0..end + if cut { 12 } else { 0 })
            .map(|i: usize| {
                if i >= end {
                    return Frame { cut: i == end, ..marked(240., None) };
                }
                let travel = 3. * i.saturating_sub(16) as f32;
                marked(185. - travel, (i >= 16).then_some(303. - travel))
            })
            .collect();
        let pictures = render(
            HistorySmoothingVideoProcessor::new(), WINDOW, &["--use-stack-crop"], &frames, camera,
        ).0;
        // By now the other face is nearer to where the followed one started.
        assert!(pictures[50].0 < 100., "cut {cut}: camera {}", pictures[50].0);
        for (i, &(_, split, marks)) in pictures[..end].iter().enumerate() {
            assert!(!split, "split at frame {i}");
            assert_eq!(marks, [true; 3], "cut {cut}, face at frame {i}");
        }
    }
}

#[test]
fn a_brief_split_holds_the_crop_without_following_or_a_minimum() {
    // The face travels past the smoothing tolerance and stays there. If it came back,
    // the crop would hold in every mode.
    let frames: Vec<_> = (0..34)
        .map(|i| {
            let x = 65. + 8. * (i as f32 - 16.).clamp(0., 5.);
            marked(x, (16..22).contains(&i).then_some(288.))
        })
        .collect();
    for flags in [
        ["--use-stack-crop", "--min-split-duration", "0"].as_slice(),
        ["--use-stack-crop", "--no-follow"].as_slice(),
    ] {
        let pictures =
            render(HistorySmoothingVideoProcessor::new(), WINDOW, flags, &frames, camera).0;
        for &(x, split, _) in &pictures[16..22] {
            assert!(!split, "{flags:?}");
            assert!((x - pictures[15].0).abs() < 1., "{flags:?}");
        }
    }
}

#[test]
fn only_a_face_of_similar_size_can_continue_a_refused_split() {
    // 24 and 22 pixels are just over and just under two thirds of the 28-pixel face's area.
    for (size, followed) in [(24., true), (22., false)] {
        let frames: Vec<_> = (0..35)
            .map(|i| {
                let mut frame = match i {
                    0..16 => marked(150., None),
                    16..23 => marked(209., Some(92.)),
                    _ => marked(209., None),
                };
                if i >= 16 {
                    frame.faces[0] = face(209., 135., size, 0.95);
                }
                frame
            })
            .collect();
        let pictures = render(
            HistorySmoothingVideoProcessor::new(), WINDOW, &["--use-stack-crop"], &frames, camera,
        ).0;
        let (x, split, _) = pictures[20];
        assert!(!split);
        assert!(if followed { x > 164. } else { x < 136. }, "size {size}: camera {x}");
    }
}

#[test]
fn an_invisible_continuing_face_does_not_advance_an_active_pan() {
    for mirrored in [false, true] {
        let place = |x: f32| if mirrored { SOURCE.0 as f32 - x } else { x };
        let frames: Vec<_> = (0..42)
            .map(|i| match i {
                0..16 => marked(place(70.), None),
                16..19 => marked(place(82. + 12. * (i - 16) as f32), None),
                19..27 => marked(place(260.), Some(place(106.))),
                _ => marked(place(260.), None),
            })
            .collect();
        let pictures: Vec<_> = render(
            HistorySmoothingVideoProcessor::new(), WINDOW, &["--use-stack-crop"], &frames, camera,
        ).0.into_iter().map(|(x, split, _)| (place(x), split)).collect();
        let held = pictures[18].0;
        assert!(held > pictures[15].0 + 5., "ordinary pan must already have started");
        for (i, &(x, split)) in pictures.iter().enumerate().take(27).skip(19) {
            assert!(!split, "split at frame {i}");
            assert!((x - held).abs() < 1., "mirrored {mirrored}, frame {i}: camera {x}, held {held}");
        }
        assert!(pictures[27].0 > held + 2., "ordinary pan resumes");
    }
}

#[test]
fn a_crop_the_shot_returns_to_within_a_second_leaves_only_for_a_face_it_would_lose() {
    // Two people fit one crop, spread too far for it, then fit it again. The crop is
    // 135 wide, so a spread over 67 takes both face centres out of it. In the last case
    // that happens late, and the crop must leave before it does.
    for (length, from, to, leaves) in [
        (RATE - 1, 56., 56., false),
        (RATE, 56., 56., true),
        (RATE - 1, 72., 72., true),
        (RATE - 1, 56., 72., true),
    ] {
        let frames: Vec<_> = (0..16 + length + 12)
            .map(|i| {
                let spread = if (16..16 + length).contains(&i) {
                    from + (to - from) * (i - 16) as f32 / (length - 1) as f32
                } else {
                    50.
                };
                marked(160. - spread, Some(160. + spread))
            })
            .collect();
        let pictures = render(
            HistorySmoothingVideoProcessor::new(), WINDOW, &["--use-stack-crop"], &frames, camera,
        ).0;
        let case = format!("{length} frames, spread {from} to {to}");
        let distance = |i: usize| (pictures[i].0 - pictures[15].0).abs();
        assert!(pictures.iter().all(|&(_, split, _)| !split), "{case}");
        if leaves {
            // A pan that stopped once under way would stay near the opening crop.
            assert!(distance(16 + WINDOW) > 30., "{case}: moved {}", distance(16 + WINDOW));
        } else {
            assert!((16..16 + length).all(|i| distance(i) < 5.), "{case}");
        }
    }
}
