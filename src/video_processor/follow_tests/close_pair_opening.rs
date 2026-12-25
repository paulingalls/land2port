use super::small_second::{is_split, scene};
use super::*;

fn pair(left: f32, right: f32) -> Frame {
    scene(vec![
        face(left, 90., 20., 0.95),
        face(right, 90., 20., 0.95),
    ])
}

fn closes_at(frame: usize, length: usize) -> Vec<Frame> {
    let mut frames = vec![pair(90., 210.); length];
    frames[frame..].fill(pair(95., 205.));
    frames
}

#[test]
fn the_opening_crop_holds_both_faces_until_the_pair_settles() {
    for (settles, centre_x) in [(10, 99.), (36, 150.)] {
        let mut frames = vec![pair(centre_x - 60., centre_x + 60.); settles + 14];
        frames[settles..].fill(pair(centre_x - 55., centre_x + 55.));
        let (pictures, _, selected) = render(
            HistorySmoothingVideoProcessor::new(),
            WINDOW,
            &["--use-stack-crop"],
            &frames,
            |picture| (is_split(picture), picture.camera(SOURCE.0)),
        );
        assert!(selected.iter().all(|faces| faces.len() == 2));
        for (i, (split, centre)) in pictures.into_iter().enumerate() {
            assert!(!split, "settles at {settles}, frame {i} split");
            if i < settles {
                assert!(
                    (centre - centre_x).abs() <= 2.,
                    "frame {i}: centre {centre}"
                );
                let crop = (centre - 67.5, centre + 67.5);
                for face in &frames[i].faces {
                    let shown = crop.1.min(face.xmax()) - crop.0.max(face.xmin());
                    assert!(shown >= face.width() * 0.75, "frame {i}: {shown} shown");
                }
            }
        }
    }
}

#[test]
fn the_opening_split_stays_when_a_held_pair_crop_cannot_be_confirmed() {
    let settles = 10;
    let ordinary = closes_at(settles, 26);
    let mut cars = ordinary.clone();
    for frame in &mut cars {
        for face in &mut frame.faces {
            *face = face.clone().with_name("car");
        }
    }
    // The wider face keeps three quarters, but loses over a quarter of the narrower width.
    let mut moves_right = ordinary.clone();
    moves_right[settles - 1] = scene(vec![face(91., 90., 16., 0.95), face(212., 90., 20., 0.95)]);
    let mut moves_left = ordinary.clone();
    moves_left[settles - 1] = scene(vec![face(87., 90., 20., 0.95), face(209., 90., 16., 0.95)]);
    let mut fits_elsewhere = ordinary.clone();
    fits_elsewhere[4..6].fill(pair(113., 225.));
    let mut leaves = ordinary.clone();
    for frame in &mut leaves[settles - 1..settles + 2] {
        frame.faces.pop();
    }
    let mut group = ordinary.clone();
    group[settles - 1].faces.push(face(278., 90., 20., 0.95));
    let mut graphic = ordinary.clone();
    graphic[settles - 1].graphic = true;
    let mut cut = ordinary.clone();
    cut[settles + 1].cut = true;
    let late = closes_at(21, 35);
    let unchanged = vec![pair(90., 210.); 26];
    for (label, frames, window, flags) in [
        ("right beyond a quarter", &moves_right, WINDOW, &[][..]),
        ("left beyond a quarter", &moves_left, WINDOW, &[][..]),
        ("clipped in a brief fit", &fits_elsewhere, WINDOW, &[][..]),
        ("second person leaves", &leaves, WINDOW, &[][..]),
        ("third layout face", &group, WINDOW, &[][..]),
        ("graphic", &graphic, WINDOW, &["--prioritize-text"][..]),
        ("short fit before cut", &cut, WINDOW, &[][..]),
        (
            "too late to confirm",
            &late,
            WINDOW,
            &["--min-split-duration", "1"][..],
        ),
        ("never settles", &unchanged, WINDOW, &[][..]),
        (
            "zero minimum",
            &ordinary,
            WINDOW,
            &["--min-split-duration", "0"][..],
        ),
        ("following disabled", &ordinary, RATE, &["--no-follow"][..]),
        ("other object", &cars, RATE, &["--object", "car"][..]),
    ] {
        let flags = [&["--use-stack-crop"][..], flags].concat();
        let split = render(
            HistorySmoothingVideoProcessor::new(),
            window,
            &flags,
            frames,
            is_split,
        )
        .0;
        assert!(split[0], "{label}: expected an opening split");
    }
}

#[test]
fn the_quarter_limit_is_inclusive_and_ends_when_a_short_shot_settles() {
    let mut frames = vec![pair(88., 213.); 12];
    frames[10..].fill(pair(113., 225.));
    let split = render(
        HistorySmoothingVideoProcessor::new(),
        WINDOW,
        &["--use-stack-crop"],
        &frames,
        is_split,
    )
    .0;
    assert!(split.iter().all(|&split| !split));
}

#[test]
fn the_held_crop_lasts_exactly_until_the_pair_settles_elsewhere() {
    let settles = 10;
    // The short shot ends before a full window confirms the settled pair.
    for length in [settles + 2, 40] {
        let mut frames = vec![pair(90., 210.); length];
        frames[settles..].fill(pair(130., 240.));
        let centres = render(
            HistorySmoothingVideoProcessor::new(),
            WINDOW,
            &["--use-stack-crop"],
            &frames,
            |picture| picture.camera(SOURCE.0),
        )
        .0;
        assert!(
            centres[..settles].iter().all(|x| (x - 150.).abs() <= 2.),
            "{length} frames: {centres:?}"
        );
        if let Some(centre) = centres.get(settles + 4) {
            assert!(*centre > 160., "still held: {centres:?}");
        }
    }
}

#[test]
fn a_face_crossing_both_edges_keeps_the_split_if_it_loses_more_than_a_quarter() {
    let wide_face = |x, y, width| {
        Hbb::default()
            .with_cxcywh(x, y, width, 40.)
            .with_name("face")
            .with_confidence(0.95)
    };
    let pair = |width| {
        scene(vec![
            wide_face(160., 25., width),
            wide_face(163., 155., 102.),
        ])
    };
    let mut frames = vec![pair(184.); 24];
    frames[10..].fill(pair(100.));
    let opening = |flags: &[&str]| {
        super::render(
            HistorySmoothingVideoProcessor::new(),
            WINDOW,
            flags,
            &frames,
            super::small_second::rows,
        )
        .0
        .remove(0)
    };
    let legacy = opening(&["--use-stack-crop", "--no-follow"]);
    assert_ne!(legacy[0], legacy[1]);
    assert!(
        opening(&["--use-stack-crop"]) == legacy,
        "expected the legacy split"
    );
}
