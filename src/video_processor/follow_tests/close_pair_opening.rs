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
    for settles in [10, 36] {
        let frames = closes_at(settles, settles + 14);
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
                assert!((centre - 150.).abs() <= 2., "frame {i}: centre {centre}");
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
    let mut moves = ordinary.clone();
    moves[settles - 1] = scene(vec![face(91., 90., 16., 0.95), face(214., 90., 20., 0.95)]);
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
        ("moves beyond a quarter", &moves, WINDOW, &[][..]),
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
    frames[10..].fill(pair(100., 204.));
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
