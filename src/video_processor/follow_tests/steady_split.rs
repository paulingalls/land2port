use super::*;

const CHANGE: usize = 70;
const END: usize = 200;
const ORIGINAL: &[(f32, f32)] = &[(72., 100.), (236., 60.)];
const RETURN: &[(f32, f32)] = &[(72., 100.), (236., 80.)];
const REARRANGED: &[(f32, f32)] = &[(72., 100.), (150., 80.), (290., 60.)];
const LOWERED: &[(f32, f32)] = &[(72., 100.), (236., 130.)];

fn frames(changed: &[(f32, f32)], return_at: usize, return_length: usize) -> Vec<Frame> {
    (0..END)
        .map(|index| {
            let faces = if index < CHANGE {
                ORIGINAL
            } else if (return_at..return_at + return_length).contains(&index) {
                RETURN
            } else {
                changed
            };
            Frame {
                faces: faces.iter().map(|&(x, y)| face(x, y, 34., 0.95)).collect(),
                marks: vec![(72., 90., 250), (236., 90., 250)],
                ..Frame::default()
            }
        })
        .collect()
}

// Source luma rises with x, so a pane's row measures which columns it shows.
fn pane_columns(picture: Picture<'_>) -> [usize; 2] {
    [100, 220].map(|y| {
        let row = picture.row(y);
        row.iter().map(|&luma| usize::from(luma)).sum::<usize>() / row.len()
    })
}

fn changed_frames(window: usize, flags: &[&str], frames: &[Frame]) -> Vec<usize> {
    let flags = [&["--use-stack-crop"][..], flags].concat();
    let pictures = render(
        HistorySmoothingVideoProcessor::new(),
        window,
        &flags,
        frames,
        pane_columns,
    )
    .0;
    pictures
        .iter()
        .enumerate()
        .filter_map(|(index, panes)| {
            panes
                .iter()
                .zip(pictures[0])
                .any(|(a, b)| a.abs_diff(b) > 12)
                .then_some(index)
        })
        .collect()
}

#[test]
fn a_brief_vertical_jump_holds_the_lower_pane_until_a_similar_crop_returns() {
    let frames = frames(LOWERED, 100, END - 100);
    let rows = render(
        HistorySmoothingVideoProcessor::new(),
        WINDOW,
        &["--use-stack-crop"],
        &frames,
        |picture| (160..320).find(|&y| picture.row(y).iter().any(|&luma| luma > 235)),
    )
    .0;
    let opening_row = rows[0].expect("the opening split shows the lower marker");
    assert_eq!(
        rows.iter()
            .position(|row| row.is_none_or(|y| y.abs_diff(opening_row) > 2)),
        None
    );
}

#[test]
fn the_whole_return_must_fit_in_the_minimum() {
    let late = frames(REARRANGED, CHANGE + 71, END - (CHANGE + 71));
    assert_eq!(changed_frames(WINDOW, &[], &late).first(), Some(&CHANGE));
    let in_time = frames(REARRANGED, CHANGE + 70, END - (CHANGE + 70));
    assert_eq!(changed_frames(WINDOW, &[], &in_time).first(), None);
}

#[test]
fn a_return_needs_a_quarter_window_and_at_least_two_frames() {
    for (window, length, first_change) in [
        (12, 2, Some(CHANGE)),
        (4, 1, Some(CHANGE)),
        (12, 3, Some(103)),
    ] {
        let frames = frames(REARRANGED, 100, length);
        assert_eq!(
            changed_frames(window, &[], &frames).first().copied(),
            first_change,
            "window {window}, return length {length}"
        );
    }
}

#[test]
fn lasting_changes_keep_the_original_transition_frame() {
    let frames = frames(REARRANGED, END, 0);
    for flags in [&[][..], &["--smooth-percentage", "30"][..]] {
        let changed = changed_frames(WINDOW, flags, &frames);
        assert_eq!(changed, (CHANGE..END).collect::<Vec<_>>(), "{flags:?}");
    }
}

#[test]
fn a_cut_ends_the_search_for_a_return() {
    let cut = 90;
    let mut frames = frames(REARRANGED, cut, END - cut);
    frames[cut].cut = true;
    assert_eq!(
        changed_frames(WINDOW, &[], &frames),
        (CHANGE..cut).collect::<Vec<_>>()
    );
}

#[test]
fn separate_similar_frames_do_not_add_up_to_a_return() {
    let mut frames = frames(REARRANGED, 100, 1);
    frames[110] = frames[100].clone();
    assert_eq!(changed_frames(WINDOW, &[], &frames).first(), Some(&CHANGE));
}

#[test]
fn a_brief_single_crop_still_replaces_the_split() {
    let frames = frames(&ORIGINAL[..1], 100, END - 100);
    assert_eq!(changed_frames(WINDOW, &[], &frames).first(), Some(&CHANGE));
}

#[test]
fn zero_duration_and_no_follow_keep_brief_split_changes() {
    // The smoothing window alone already sees this return, without extra look-ahead.
    let back = CHANGE + 6;
    let mut frames = frames(REARRANGED, back, END - back);
    for frame in &mut frames[CHANGE + 3..back] {
        frame.faces[2] = face(290., 130., 34., 0.95);
    }
    assert_eq!(changed_frames(WINDOW, &[], &frames).first(), None);
    for flags in [&["--min-split-duration", "0"][..], &["--no-follow"][..]] {
        let changed = changed_frames(WINDOW, flags, &frames);
        assert_eq!(changed, (CHANGE..back).collect::<Vec<_>>(), "{flags:?}");
    }
}
