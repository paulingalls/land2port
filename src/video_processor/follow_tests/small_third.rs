use super::*;

#[test]
fn a_small_third_face_does_not_change_the_delivered_split() {
    let frames: Vec<_> = (0..40)
        .map(|i| {
            let drift = if (5..32).contains(&i) { 9. } else { 0. };
            Frame {
                faces: vec![
                    face(140. + drift, 90., 42., 0.95),
                    face(251. + drift, 90., 36., 0.95).with_cxcywh(251. + drift, 90., 36., 24.),
                ],
                ..Frame::default()
            }
        })
        .collect();

    for (width, ignored) in [(11., true), (12., true), (13., false)] {
        let mut three = frames.clone();
        for i in (5..32).chain([35, 37]) {
            let third = face(160., 90., 12., 0.95).with_cxcywh(160., 90., width, 12.);
            three[i].faces.insert(i % 3, third);
        }
        let flags = ["--use-stack-crop", "--min-split-duration", "0"];
        let read = |picture: Picture<'_>| (picture.row(100).to_vec(), picture.row(220).to_vec());
        let history = |frames: &[Frame]| {
            render(HistorySmoothingVideoProcessor::new(), WINDOW, &flags, frames, read).0
        };
        let simple = |window, frames: &[Frame]| {
            render(SimpleSmoothingVideoProcessor::new(), window, &flags, frames, read).0
        };
        for (mode, baseline, actual) in [
            ("history", history(&frames), history(&three)),
            ("simple", simple(WINDOW, &frames), simple(WINDOW, &three)),
            ("immediate", simple(0, &frames), simple(0, &three)),
        ] {
            if ignored || mode == "immediate" {
                assert_eq!(baseline == actual, ignored, "{mode}: third face {width}×12");
            }
        }
    }
}

#[test]
fn the_third_face_is_kept_outside_stacked_face_following() {
    let two = Frame {
        faces: vec![face(54., 90., 42., 0.95), face(251., 90., 30., 0.95)],
        ..Frame::default()
    };
    let mut three = two.clone();
    three.faces.push(face(160., 90., 12., 0.95));
    let picture = |flags: &[&str], frame: Frame| {
        render(SimpleSmoothingVideoProcessor::new(), 0, flags, &[frame], |picture| {
            (picture.row(100).to_vec(), picture.row(220).to_vec())
        }).0
    };
    let legacy = ["--use-stack-crop", "--no-follow"];
    let legacy_pair = picture(&legacy, two.clone());
    let legacy_three = picture(&legacy, three.clone());
    assert!(legacy_pair != legacy_three, "no-follow keeps the third face in the layout");

    for face in &mut three.faces {
        *face = face.clone().with_name("person");
    }
    assert!(picture(&["--use-stack-crop", "--object", "person"], three) == legacy_three);

    let two = Frame { faces: vec![face(100., 90., 42., 0.95), face(140., 90., 30., 0.95)], ..two };
    let mut three = two.clone();
    three.faces.push(face(188., 90., 12., 0.95));
    assert!(picture(&[], two) != picture(&[], three), "unstacked framing uses all three");
}
