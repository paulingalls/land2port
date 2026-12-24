use super::small_second::{is_split, scene};
use super::*;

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
        ("zero minimum", &frames, WINDOW, "0", true),
        (
            "crossing past minimum but inside smoothing window",
            &frames,
            RATE,
            "0.5",
            true,
        ),
    ] {
        let split = splits(frames, window, minimum);
        if opening_split {
            assert!(
                split[..change].iter().all(|&v| v),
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
