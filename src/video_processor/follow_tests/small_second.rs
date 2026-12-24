use super::*;

pub(super) fn scene(faces: Vec<Hbb>) -> Frame {
    Frame {
        faces,
        // Use a stationary source gradient so the pane rows reveal only reframing.
        marks: vec![(0., 0., 0)],
        ..Frame::default()
    }
}

pub(super) fn rows(picture: Picture<'_>) -> [Vec<u8>; 2] {
    [100, 220].map(|y| picture.row(y).to_vec())
}

#[test]
fn a_small_second_face_renders_like_the_larger_face_alone_in_every_mode() {
    let flags = ["--use-stack-crop"];
    for (large_x, small_x, size) in [(62., 250., 20.), (250., 62., 19.)] {
        let large = face(large_x, 90., 40., 0.95);
        let small = face(small_x, 90., size, 0.95);
        let alone = vec![scene(vec![large.clone()]); 12];
        let pair: Vec<_> = (0..alone.len())
            .map(|i| {
                if i % 2 == 0 {
                    scene(vec![small.clone(), large.clone()])
                } else {
                    scene(vec![large.clone(), small.clone()])
                }
            })
            .collect();
        let history = |frames: &[Frame]| {
            render(
                HistorySmoothingVideoProcessor::new(),
                WINDOW,
                &flags,
                frames,
                rows,
            )
            .0
        };
        let simple = |window, frames: &[Frame]| {
            render(
                SimpleSmoothingVideoProcessor::new(),
                window,
                &flags,
                frames,
                rows,
            )
            .0
        };
        for (mode, alone, pair) in [
            ("history", history(&alone), history(&pair)),
            ("simple", simple(WINDOW, &alone), simple(WINDOW, &pair)),
            ("immediate", simple(0, &alone), simple(0, &pair)),
        ] {
            assert!(
                alone == pair,
                "{mode}, smaller face {size}, larger face at {large_x}"
            );
        }
    }
}

#[test]
fn a_pair_left_by_the_small_third_rule_can_reduce_to_one() {
    let large = face(62., 90., 40., 0.95);
    let picture = |faces| {
        render(
            SimpleSmoothingVideoProcessor::new(),
            0,
            &["--use-stack-crop", "--min-area-ratio", "0"],
            &[scene(faces)],
            rows,
        )
        .0
    };
    let three = vec![
        face(150., 90., 8., 0.95),
        face(250., 90., 20., 0.95),
        large.clone(),
    ];
    assert!(picture(three) == picture(vec![large]));
}

#[test]
fn larger_second_faces_and_groups_outside_the_rule_keep_their_layout() {
    let picture = |faces, flags: &[&str]| {
        render(
            SimpleSmoothingVideoProcessor::new(),
            0,
            flags,
            &[scene(faces)],
            rows,
        )
        .0
    };
    let large = face(62., 90., 40., 0.95);
    let alone = picture(vec![large.clone()], &["--use-stack-crop"]);
    let cases = [
        vec![large.clone(), face(250., 90., 21., 0.95)],
        vec![
            large.clone(),
            face(150., 90., 19., 0.95),
            face(258., 90., 19., 0.95),
        ],
        vec![
            large,
            face(102., 90., 19., 0.95),
            face(228., 90., 19., 0.95),
            face(268., 90., 19., 0.95),
        ],
    ];
    for faces in cases {
        let count = faces.len();
        let before = picture(faces.clone(), &["--use-stack-crop", "--no-follow"]);
        assert!(
            before != alone,
            "{count} faces must exercise a distinct layout"
        );
        assert!(
            picture(faces, &["--use-stack-crop"]) == before,
            "{count} faces"
        );
    }
}

pub(super) fn is_split(picture: Picture<'_>) -> bool {
    let [top, bottom] = [100, 220].map(|y| {
        picture
            .row(y)
            .iter()
            .map(|&p| usize::from(p))
            .sum::<usize>()
    });
    top.abs_diff(bottom) > 40 * picture.row(100).len()
}

#[test]
fn history_holds_a_split_through_a_short_crossing_and_changes_on_a_lasting_one() {
    let brief = 14..19;
    let lasting = 30;
    let frames: Vec<_> = (0..46)
        .map(|i| {
            let size = if brief.contains(&i) || i >= lasting {
                19.
            } else {
                23.
            };
            scene(vec![face(62., 90., 40., 0.95), face(250., 90., size, 0.95)])
        })
        .collect();
    let split = render(
        HistorySmoothingVideoProcessor::new(),
        RATE,
        &["--use-stack-crop", "--min-split-duration", "0"],
        &frames,
        is_split,
    )
    .0;
    assert_eq!(split.iter().position(|&split| !split), Some(lasting));
    assert!(split[lasting..].iter().all(|&split| !split));
}
