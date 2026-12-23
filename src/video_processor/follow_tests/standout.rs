use super::*;

fn person(x: f32) -> Frame {
    Frame {
        heads: vec![head(x, 106., 36.)],
        bodies: vec![body::person(x - 35., 79., x + 35., 178.)],
        marks: vec![(x, 106., 255)],
        ..Frame::default()
    }
}

#[test]
fn a_lone_or_dominant_person_starts_a_pan_after_a_quarter_second() {
    for rival in [false, true] {
        let frames: Vec<_> = (0..48)
            .map(|i| {
                let x = 78. + (i as f32 - 19.).clamp(0., 19.) * 2.;
                let mut frame = person(x);
                if rival || i >= 24 {
                    if i >= 24 {
                        frame.heads.push(head(235., 60., 80.));
                        frame.bodies.push(body::person(150., 15., 320., 180.));
                    } else {
                        frame.heads.push(head(246., 106., 17.));
                        frame.bodies.push(body::person(222., 90., 270., 170.));
                    }
                }
                frame
            })
            .collect();
        let measure = |p: Picture<'_>| (p.camera(SOURCE.0), p.shows_subject());
        let (history, _, selected) = render(
            HistorySmoothingVideoProcessor::new(),
            WINDOW,
            &[],
            &frames,
            measure,
        );
        assert!(selected[..6].iter().all(Vec::is_empty));
        for (i, frame) in selected.iter().enumerate().skip(6) {
            assert_eq!(frame.len(), 1, "frame {i}: {frame:?}");
        }
        assert_eq!(selected[6], vec![(78., 106.)]);
        assert_eq!(selected[47], vec![(116., 106.)]);

        let cameras: Vec<_> = history[..19].iter().map(|&(x, _)| x).collect();
        assert!((cameras[0] - 160.).abs() < 4., "{cameras:?}");
        assert!(
            cameras.iter().filter(|&&x| x > 83. && x < 155.).count() >= 3,
            "{cameras:?}"
        );
        assert!(
            cameras.windows(2).all(|xs| (xs[1] - xs[0]).abs() < 15.),
            "{cameras:?}"
        );
        for window in [WINDOW, 0] {
            let (pictures, _, _) = render(
                SimpleSmoothingVideoProcessor::new(),
                window,
                &[],
                &frames,
                measure,
            );
            let (camera, visible) = pictures[47];
            assert!(visible && (camera - 116.).abs() < 18., "{window}: {camera}");
        }
        let (camera, visible) = history[47];
        assert!(visible && (camera - 116.).abs() < 12., "{camera}");
    }
}

#[test]
fn unclear_or_interrupted_candidates_keep_the_centered_crop() {
    let single = person(75.);
    let mut similar = single.clone();
    similar.heads.push(head(250., 106., 36.));
    similar.bodies.push(body::person(215., 79., 285., 178.));
    let mut near_rival = single.clone();
    near_rival.heads.push(head(250., 106., 19.));
    let mut headless_rival = single.clone();
    headless_rival
        .bodies
        .push(body::person(215., 79., 285., 178.));
    let mut orphan = single.clone();
    orphan.bodies.clear();
    let mut oversized = single.clone();
    oversized.bodies = vec![body::person(55., 93., 95., 144.)];
    let mut small = single.clone();
    small.heads = vec![head(75., 106., 15.)];
    let mut cut = person(79.);
    cut.cut = true;

    for (name, frames) in [
        ("similar heads", vec![similar; 22]),
        ("near-sized rival", vec![near_rival; 22]),
        ("headless rival", vec![headless_rival; 22]),
        ("unaccompanied head", vec![orphan; 22]),
        ("head fills its body", vec![oversized; 22]),
        (
            "short sighting",
            [vec![single.clone(); 6], vec![Frame::default(); 16]].concat(),
        ),
        (
            "miss",
            [
                vec![single.clone(); 6],
                vec![Frame::default()],
                vec![single.clone(); 6],
            ]
            .concat(),
        ),
        (
            "cut",
            [vec![single.clone(); 6], vec![cut], vec![person(79.); 5]].concat(),
        ),
        (
            "different head",
            [vec![single.clone(); 6], vec![person(248.); 6]].concat(),
        ),
        ("different size", [vec![small; 6], vec![single; 6]].concat()),
    ] {
        let (cameras, _, selected) = render(
            HistorySmoothingVideoProcessor::new(),
            WINDOW,
            &[],
            &frames,
            |p| p.camera(SOURCE.0),
        );
        assert!(selected.iter().all(Vec::is_empty), "{name}: {selected:?}");
        assert!(
            cameras.iter().all(|x| (x - 160.).abs() < 4.),
            "{name}: {cameras:?}"
        );
    }
}

#[test]
fn a_face_takes_over_after_a_quarter_second_and_a_cut_reopens_admission() {
    let frames: Vec<_> = (0..130)
        .map(|i| {
            let mut frame = person(83.);
            if (14..27).contains(&i) {
                frame.faces = vec![face(83., 106., 36., 0.6)];
            } else if (32..65).contains(&i) {
                frame.faces = vec![face(244., 106., 36., 0.95)];
            }
            frame.cut = i == 102;
            frame
        })
        .collect();
    let (cameras, _, selected) = render(
        HistorySmoothingVideoProcessor::new(),
        WINDOW,
        &["--use-stack-crop"],
        &frames,
        |p| p.camera(SOURCE.0),
    );
    assert_eq!(selected[14], vec![(83., 106.)]);
    assert!(selected[32..38].iter().all(|frame| frame == &[(83., 106.)]));
    assert_eq!(selected[38], vec![(244., 106.)]);
    assert!(selected[65..108].iter().all(Vec::is_empty));
    assert_eq!(selected[108], vec![(83., 106.)]);
    for (i, x) in [(29, 83.), (60, 244.), (100, 244.), (129, 83.)] {
        assert!((cameras[i] - x).abs() < 10., "frame {i}: {cameras:?}");
    }
}

#[test]
fn an_uneven_source_clock_confirms_on_the_first_tick_at_or_after_the_quarter_second() {
    let times = [100, 102, 105, 107, 112, 113, 116, 120];
    let (_, _, selected) = render_timed(
        SOURCE,
        SimpleSmoothingVideoProcessor::new(),
        0,
        &[],
        &vec![person(75.); times.len()],
        Some(((2, 103).into(), &times)),
        |_| (),
    );
    assert!(selected[..5].iter().all(Vec::is_empty));
    assert_eq!(selected[5], vec![(75., 106.)]);
}

#[test]
fn a_chance_face_does_not_stop_following_someone_seen_from_behind() {
    let mut frames: Vec<_> = (0..60)
        .map(|i| person(83. + (i as f32 - 24.).clamp(0., 24.) * 4.))
        .collect();
    for (i, x) in [(0, 244.), (1, 244.), (12, 244.), (20, 112.)] {
        frames[i].faces = vec![face(x, 106., 36., 0.95)];
    }
    let (cameras, _, selected) = render(
        HistorySmoothingVideoProcessor::new(),
        WINDOW,
        &[],
        &frames,
        |p| p.camera(SOURCE.0),
    );
    assert_eq!(selected[1], vec![(244., 106.)]);
    assert!(selected[8..25].iter().all(|frame| frame == &[(83., 106.)]));
    assert_eq!(selected[59], vec![(179., 106.)]);
    assert!((cameras[59] - 179.).abs() < 10., "{cameras:?}");
}
