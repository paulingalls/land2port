use super::small_second::{is_split, scene};
use super::*;

fn pair(second_x: f32, second_size: f32) -> Frame {
    scene(vec![face(62., 90., 40., 0.95), face(second_x, 90., second_size, 0.95)])
}

#[test]
fn an_opening_split_is_skipped_only_for_a_second_face_that_becomes_small_in_time() {
    let change = 20;
    let frames: Vec<_> = (0..44)
        .map(|i| {
            let size = if i < change { 23. } else { 19. };
            scene(vec![face(62., 90., 40., 0.95), face(250., 90., size, 0.95)])
        })
        .collect();
    let mut leaves = frames.clone();
    for frame in &mut leaves[change..] {
        frame.faces.pop();
    }
    let mut cut = frames.clone();
    cut[change].cut = true;
    let mut repeated = frames.clone();
    repeated.extend(frames.clone());
    repeated[frames.len()].cut = true;
    let mut recovers = frames.clone();
    recovers[change + 4..].fill(pair(250., 23.));
    let mut recovers_late = frames.clone();
    recovers_late[change + WINDOW + 1..].fill(pair(250., 23.));
    let mut last_frame = vec![pair(250., 23.); 44];
    last_frame[43] = pair(250., 19.);
    let mut returns_small = frames.clone();
    for frame in &mut returns_small[change..change + 2] {
        frame.faces.pop();
    }
    let mut close = frames.clone();
    close[change..].fill(pair(120., 23.));
    // The whole confirming run must fit in the smoothing window, or only the
    // window, not the minimum, would keep the opening split.
    let mut past_minimum = frames.clone();
    past_minimum[14..].fill(pair(250., 19.));

    let splits = |frames: &[Frame], window, minimum| {
        render(
            HistorySmoothingVideoProcessor::new(),
            window,
            &["--use-stack-crop", "--min-split-duration", minimum],
            frames,
            is_split,
        )
        .0
    };
    for (label, frames, window, minimum, opening_split) in [
        ("small second", &frames, WINDOW, "3", false),
        ("small second after a cut", &repeated, WINDOW, "3", false),
        ("second person leaves", &leaves, WINDOW, "3", true),
        ("cut before crossing", &cut, WINDOW, "3", true),
        ("second face recovers within the window", &recovers, WINDOW, "3", true),
        ("second face recovers after the window", &recovers_late, WINDOW, "3", false),
        ("one small frame ends the shot", &last_frame, WINDOW, "3", true),
        ("second person leaves, then returns small", &returns_small, WINDOW, "3", true),
        ("faces come close", &close, WINDOW, "3", true),
        ("zero minimum", &frames, WINDOW, "0", true),
        (
            "crossing past minimum but inside smoothing window",
            &past_minimum,
            RATE,
            "0.5",
            true,
        ),
    ] {
        let split = splits(frames, window, minimum);
        if opening_split {
            assert!(
                split[..14].iter().all(|&v| v),
                "{label}: expected an opening split"
            );
        } else {
            assert!(
                split.iter().all(|&v| !v),
                "{label}: expected only single crops"
            );
        }
    }
}
