use super::small_second::{is_split, scene};
use super::*;

fn pair(right_edge: f32) -> Frame {
    scene(vec![
        face(20., 90., 20., 0.95),
        face(right_edge + 10., 90., 20., 0.95),
    ])
}

fn columns(picture: Picture<'_>) -> [[f32; 2]; 2] {
    [80, 240].map(|y| {
        let row = picture.row(y);
        let (left, right) = row.split_at(row.len() / 2);
        let mean_column = |half: &[u8]| {
            let mean = half.iter().map(|&luma| f32::from(luma)).sum::<f32>() / half.len() as f32;
            (mean - 24.) * 320. / 192. + 1.25
        };
        let (left, right) = (mean_column(left), mean_column(right));
        let quarter = (right - left) / 2.;
        [left - quarter, right + quarter]
    })
}

fn assert_each_face_once(panes: [[f32; 2]; 2], faces: &[Hbb]) {
    // The gradient and encoding locate a pane edge to within two source pixels.
    for (i, face) in faces.iter().enumerate() {
        let [start, end] = panes[i];
        let [other_start, other_end] = panes[1 - i];
        assert!(start >= -2. && end <= 321., "{panes:?}");
        assert!(
            start <= face.xmin() + 2. && end >= face.xmax() - 2.,
            "{panes:?}"
        );
        assert!(
            other_end <= face.xmin() + 2. || other_start >= face.xmax() - 2.,
            "{panes:?}"
        );
    }
}

fn pane_marker_rows(picture: Picture<'_>) -> [Vec<f32>; 2] {
    [0, 160].map(|start| {
        let mut centres = Vec::new();
        let mut first = None;
        for y in 0..160 {
            if picture.row(start + y).iter().any(|&luma| luma > 235) {
                first.get_or_insert(y);
            } else if let Some(first) = first.take() {
                centres.push((first + y - 1) as f32 / 2.);
            }
        }
        centres
    })
}

#[test]
fn a_face_that_would_show_twice_has_one_whole_pane_in_every_mode() {
    for mirrored in [false, true] {
        let mut frame = pair(149.);
        if mirrored {
            frame.faces = frame
                .faces
                .iter()
                .map(|face_box| face(320. - face_box.cx(), 90., 20., 0.95))
                .collect();
        } else {
            frame.faces.reverse();
        }
        for face in &frame.faces {
            frame.marks.extend([70., 110.].map(|y| (face.cx(), y, 250)));
        }
        let mut faces = frame.faces.clone();
        faces.sort_by(|a, b| a.cx().total_cmp(&b.cx()));
        let frames = vec![frame; 9];
        let flags = ["--use-stack-crop"];
        let measure = |picture: Picture<'_>| (columns(picture), pane_marker_rows(picture));
        let history = render(
            HistorySmoothingVideoProcessor::new(),
            WINDOW,
            &flags,
            &frames,
            measure,
        )
        .0;
        let simple = render(
            SimpleSmoothingVideoProcessor::new(),
            WINDOW,
            &flags,
            &frames,
            measure,
        )
        .0;
        let immediate = render(
            SimpleSmoothingVideoProcessor::new(),
            0,
            &["--use-stack-crop", "--smooth-duration", "0"],
            &frames,
            measure,
        )
        .0;
        for (panes, marker_rows) in history.into_iter().chain(simple).chain(immediate) {
            assert_each_face_once(panes, &faces);
            let zoomed = panes[usize::from(mirrored)];
            assert!((zoomed[1] - zoomed[0] - 145.).abs() < 4., "{panes:?}");
            let centred = panes[usize::from(!mirrored)];
            let face_centre = faces[usize::from(!mirrored)].cx();
            assert!(
                ((centred[0] + centred[1]) / 2. - face_centre).abs() < 4.,
                "{panes:?}"
            );
            for ([left, right], marker_rows) in panes.into_iter().zip(marker_rows) {
                let [first, second] = marker_rows.as_slice() else {
                    panic!("expected two vertical markers per pane: {marker_rows:?}");
                };
                let height = 160. * 40. / (second - first);
                assert!(
                    (height - (right - left) * 8. / 9.).abs() < 4.,
                    "{height}, {panes:?}"
                );
                let source_top = 70. - first * height / 160.;
                assert!(source_top >= -2. && source_top + height <= 182.);
            }
        }
    }
}

#[test]
fn distinct_or_unworkable_panes_keep_the_original_split() {
    let close_to_edge = |edge| {
        scene(vec![
            face(20., 90., 30., 0.95),
            Hbb::from_xywh(edge, 75., 165. - edge, 30.)
                .with_name("face")
                .with_confidence(0.95),
        ])
    };
    for (label, frame) in [
        ("exactly half", pair(150.)),
        ("already separate", pair(153.)),
        (
            "vertically separate",
            scene(vec![face(22., 17., 24., 0.95), face(152., 162., 24., 0.95)]),
        ),
        ("under 60 percent", close_to_edge(98.)),
        (
            "overlapping faces",
            scene(vec![
                box_face(4., 75., 104., 30.),
                box_face(99., 75., 66., 30.),
            ]),
        ),
        (
            "insufficient horizontal comfort",
            scene(vec![
                box_face(1., 75., 72., 30.),
                box_face(99.2, 75., 65.8, 30.),
            ]),
        ),
        (
            "insufficient vertical comfort",
            scene(vec![
                Hbb::from_xywh(10., 25., 20., 130.)
                    .with_name("face")
                    .with_confidence(0.95),
                face(159., 90., 30., 0.95),
            ]),
        ),
    ] {
        let measure = |picture: Picture<'_>| (is_split(picture), columns(picture));
        let original = render(
            SimpleSmoothingVideoProcessor::new(),
            0,
            &["--use-stack-crop", "--no-follow"],
            std::slice::from_ref(&frame),
            measure,
        )
        .0[0];
        let actual = render(
            SimpleSmoothingVideoProcessor::new(),
            0,
            &["--use-stack-crop"],
            &[frame],
            measure,
        )
        .0[0];
        assert!(original.0, "{label}: original layout must split");
        assert_eq!(actual, original, "{label}");
    }
}

#[test]
fn history_keeps_the_panes_through_a_brief_excursion_across_the_limit() {
    for (before, during) in [(149., 153.), (153., 149.)] {
        let mut frames = vec![pair(before); 49];
        frames[15..25].fill(pair(during));
        for minimum in ["3", "0"] {
            let pictures = render(
                HistorySmoothingVideoProcessor::new(),
                RATE,
                &["--use-stack-crop", "--min-split-duration", minimum],
                &frames,
                columns,
            )
            .0;
            if before == 149. {
                assert_each_face_once(pictures[0], &frames[0].faces);
            }
            for (i, panes) in pictures.iter().enumerate() {
                for (edges, original) in panes.iter().zip(pictures[0]) {
                    assert!(
                        (edges[0] - original[0]).abs() <= 2.
                            && (edges[1] - original[1]).abs() <= 2.,
                        "minimum {minimum}, starting at {before}, frame {i}: {panes:?} vs {:?}",
                        pictures[0]
                    );
                }
            }
        }
    }
}

fn box_face(x: f32, y: f32, width: f32, height: f32) -> Hbb {
    Hbb::from_xywh(x, y, width, height)
        .with_name("face")
        .with_confidence(0.95)
}

#[test]
fn panes_can_separate_at_sixty_percent_and_at_the_source_edges() {
    let limit = scene(vec![
        box_face(5., 75., 30., 30.),
        box_face(99.2, 75., 65.8, 30.),
    ]);
    let at_edge = |y| {
        let mut frame = scene(vec![face(20., y, 20., 0.95), face(159., y, 20., 0.95)]);
        frame.marks.extend([(20., y, 250), (159., y, 250)]);
        frame
    };
    for (frame, width, markers) in [
        (limit, 96., 0),
        (at_edge(10.), 145., 1),
        (at_edge(170.), 145., 1),
    ] {
        let (panes, marker_rows) = render(
            SimpleSmoothingVideoProcessor::new(),
            0,
            &["--use-stack-crop"],
            std::slice::from_ref(&frame),
            |picture| (columns(picture), pane_marker_rows(picture)),
        )
        .0
        .remove(0);
        assert_each_face_once(panes, &frame.faces);
        assert!((panes[0][1] - panes[0][0] - width).abs() < 4., "{panes:?}");
        for rows in marker_rows {
            assert_eq!(rows.len(), markers, "face missing from its pane: {rows:?}");
        }
    }
}

#[test]
fn faces_detected_just_past_the_source_edge_still_get_separate_panes() {
    // Detections of a cut-off face can end a pixel or two outside the source.
    let middle = |y| box_face(149., y, 20., 20.);
    let mirrored = box_face(151., 80., 20., 20.);
    for (side, faces, inside) in [
        ("left", [box_face(-1.5, 80., 20., 20.), middle(80.)], box_face(0., 80., 18.5, 20.)),
        ("right", [box_face(301.5, 80., 20., 20.), mirrored], box_face(301.5, 80., 18.5, 20.)),
        ("top", [box_face(10., -1.5, 20., 20.), middle(1.)], box_face(10., 0., 20., 18.5)),
        ("bottom", [box_face(10., 161.5, 20., 20.), middle(159.)], box_face(10., 161.5, 20., 18.5)),
    ] {
        let panes = render(
            SimpleSmoothingVideoProcessor::new(),
            0,
            &["--use-stack-crop"],
            &[scene(faces.to_vec())],
            columns,
        )
        .0
        .remove(0);
        println!("{side}: {panes:?}");
        let mut visible = [inside, faces[1].clone()];
        visible.sort_by(|a, b| a.cx().total_cmp(&b.cx()));
        assert_each_face_once(panes, &visible);
    }
}

#[test]
fn only_stacked_followed_layout_pairs_get_separate_panes() {
    let base = pair(149.);
    let without_following = |frame: &Frame, extra| {
        let flags = [&["--use-stack-crop", "--no-follow"][..], extra].concat();
        render(
            SimpleSmoothingVideoProcessor::new(),
            0,
            &flags,
            std::slice::from_ref(frame),
            columns,
        )
        .0[0]
    };
    let with_layout = |frame: &Frame, flags| {
        render(
            SimpleSmoothingVideoProcessor::new(),
            0,
            flags,
            std::slice::from_ref(frame),
            columns,
        )
        .0[0]
    };
    let cars = scene(
        base.faces
            .iter()
            .cloned()
            .map(|face| face.with_name("car"))
            .collect(),
    );
    let legacy = without_following(&base, &[]);
    let car_panes = with_layout(&cars, &["--use-stack-crop", "--object", "car"]);
    assert_eq!(car_panes, legacy);
    assert!(legacy[0][1] > base.faces[1].xmin() + 6.);

    let unstacked = with_layout(&base, &[]);
    assert_eq!(unstacked[0], unstacked[1]);

    // The middle face shows mostly, but not wholly, in both panes of the three-face split.
    let group = scene(vec![
        face(25., 90., 20., 0.95),
        face(153., 90., 36., 0.95),
        face(290., 90., 20., 0.95),
    ]);
    let original = without_following(&group, &[]);
    let middle = &group.faces[1];
    assert!(
        original[0][1] > middle.cx() + 6. && original[1][0] < middle.cx() - 6.,
        "{original:?}"
    );
    assert_eq!(with_layout(&group, &["--use-stack-crop"]), original);

    let mut reduced = base.clone();
    reduced.faces.push(face(270., 90., 8., 0.95));
    let (panes, _, selected) = render(
        SimpleSmoothingVideoProcessor::new(),
        0,
        &["--use-stack-crop", "--min-area-ratio", "0"],
        &[reduced],
        columns,
    );
    assert_eq!(selected[0].len(), 3);
    assert_each_face_once(panes[0], &base.faces);
}
