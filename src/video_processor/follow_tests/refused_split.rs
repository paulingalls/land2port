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
                let travel = if length > WINDOW { 3. * (i - 16).min(length) as f32 } else { 0. };
                marked(209. - travel, (i < 16 + length).then_some(92. - travel))
            })
            .collect();
        let pictures = render(
            HistorySmoothingVideoProcessor::new(), WINDOW, &["--use-stack-crop"], &frames, camera,
        ).0;
        // The opening crop favours the left face. For the longer run, a direct
        // match from the continuation would favour it too.
        assert!(pictures[20].0 > 164., "length {length}: camera {}", pictures[20].0);
        assert!(!pictures[20].1);
        assert_eq!(pictures[20].2, [true; 3]);
    }
}

#[test]
fn a_refused_split_without_a_continuation_follows_forward_until_the_shot_ends() {
    for cut in [false, true] {
        let end = 40;
        let frames: Vec<_> = (0..end + if cut { 12 } else { 0 })
            .map(|i: usize| {
                if i >= end {
                    return Frame { cut: i == end, ..marked(240., None) };
                }
                let travel = 3. * i.saturating_sub(16) as f32;
                marked(155. - travel, (i >= 16).then_some(280. - travel))
            })
            .collect();
        let pictures = render(
            HistorySmoothingVideoProcessor::new(), WINDOW, &["--use-stack-crop"], &frames, camera,
        ).0;
        assert!(pictures[35].0 < 118., "cut {cut}: camera {}", pictures[35].0);
        for (i, &(_, split, marks)) in pictures[..end].iter().enumerate() {
            assert!(!split, "split at frame {i}");
            assert_eq!(marks, [true; 3], "cut {cut}, face at frame {i}");
        }
    }
}

#[test]
fn split_following_keeps_admission_timing_and_legacy_holds() {
    for length in [6, 24, 28] {
        let start = 16;
        let end = start + length;
        let frames: Vec<_> = (0..end + 12)
            .map(|i| {
                let active = (start..end).contains(&i);
                let x = if active { 65. + 3. * (i - start) as f32 } else { 65. };
                marked(x, active.then_some(288.))
            })
            .collect();
        let read = |flags: &[&str]| {
            render(HistorySmoothingVideoProcessor::new(), WINDOW, flags, &frames, camera).0
        };
        if length >= 24 {
            let pictures = read(&["--use-stack-crop", "--min-split-duration", "1"]);
            let delivered: Vec<_> = pictures.iter().enumerate()
                .filter_map(|(i, &(_, split, _))| split.then_some(i))
                .collect();
            assert_eq!(delivered, (start..end).collect::<Vec<_>>());
        } else {
            for flags in [
                ["--use-stack-crop", "--min-split-duration", "0"].as_slice(),
                ["--use-stack-crop", "--no-follow"].as_slice(),
            ] {
                let pictures = read(flags);
                for &(x, split, _) in &pictures[start..end] {
                    assert!(!split, "{flags:?}");
                    assert!((x - pictures[start - 1].0).abs() < 1., "{flags:?}");
                }
            }
        }
    }
}

#[test]
fn an_invisible_continuing_face_does_not_advance_an_active_pan() {
    let frames: Vec<_> = (0..42)
        .map(|i| match i {
            0..16 => marked(70., None),
            16..19 => marked(82. + 12. * (i - 16) as f32, None),
            19..27 => marked(260., Some(106.)),
            _ => marked(260., None),
        })
        .collect();
    let pictures = render(
        HistorySmoothingVideoProcessor::new(), WINDOW, &["--use-stack-crop"], &frames, camera,
    ).0;
    let held = pictures[18].0;
    assert!(held > pictures[15].0 + 5., "ordinary pan must already have started");
    for (i, &(x, split, _)) in pictures.iter().enumerate().take(27).skip(19) {
        assert!(!split, "split at frame {i}");
        assert!((x - held).abs() < 1., "frame {i}: camera {x}, held {held}");
    }
    assert!(pictures[27].0 > held + 2., "ordinary pan resumes");
}
