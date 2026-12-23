use super::*;

/// Lists the frames where the picture changes between one crop and a split.
fn layout_changes(flags: &[&str], frames: &[Frame]) -> Vec<usize> {
    let history = HistorySmoothingVideoProcessor::new();
    // Every source column is one shade, so only a split has rows that differ.
    let split = |p: Picture<'_>| {
        let differs = |(a, b): (&u8, &u8)| a.abs_diff(*b) > 20;
        p.row(40).iter().zip(p.row(200)).any(differs)
    };
    let pictures = render(history, WINDOW, flags, frames, split).0;
    (1..pictures.len())
        .filter(|&i| pictures[i] != pictures[i - 1])
        .collect()
}

#[test]
fn a_split_starts_mid_shot_only_when_it_lasts() {
    let frames: Vec<_> = (0..90)
        .map(|i| {
            let mut frame = Frame {
                faces: vec![face(72., 100., 34., 0.95)],
                marks: vec![(-50., -50., 0)],
                cut: i == 80,
                ..Frame::default()
            };
            // Shorter than the look-ahead: 10..17 and 76..80. Lasting: 30..60, with gaps.
            if i != 35 && matches!(i, 10..17 | 30..44 | 49..60 | 76..80) {
                frame.faces.push(face(236., 100., 34., 0.95));
            }
            // A third face changes the split partway through.
            if matches!(i, 13..17 | 32..35) {
                frame.faces.push(face(290., 100., 34., 0.95));
            }
            frame
        })
        .collect();
    let changes = layout_changes(&["--use-stack-crop"], &frames);
    assert_eq!(changes, [30, 60]);
    let unchanged = layout_changes(&["--use-stack-crop", "--no-follow"], &frames);
    assert!(unchanged.len() > 2, "--no-follow keeps 0.5.0 splits: {unchanged:?}");
}
