use super::*;

/// Lists the frames where the picture changes between one crop and a split.
fn layout_changes(flags: &[&str], frames: &[Frame]) -> Vec<usize> {
    let history = HistorySmoothingVideoProcessor::new();
    let pictures = render(history, WINDOW, flags, frames, is_split).0;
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
    let changes = layout_changes(&["--use-stack-crop", "--min-split-duration", "0"], &frames);
    assert_eq!(changes, [30, 60]);
    let unchanged = layout_changes(&["--use-stack-crop", "--no-follow"], &frames);
    assert!(unchanged.len() > 2, "--no-follow keeps 0.5.0 splits: {unchanged:?}");
}

// Below the identity bands, only a split shows different source columns in its two panes.
fn is_split(picture: Picture<'_>) -> bool {
    picture.row(100).iter().zip(picture.row(220)).any(|(a, b)| a.abs_diff(*b) > 20)
}

fn split_frame(split: bool) -> Frame {
    let mut frame = Frame {
        faces: vec![face(72., 100., 34., 0.95)],
        ..Frame::default()
    };
    if split {
        frame.faces.push(face(236., 100., 34., 0.95));
    }
    frame
}

#[test]
fn mid_shot_split_needs_the_full_minimum_and_tolerates_only_short_gaps() {
    let cases: &[(&str, usize, &[usize], bool)] = &[
        ("3", 71, &[], false),
        ("3", 72, &[12, 28], true),
        ("3", 73, &[71], true),
        ("3", 72, &[28, 29], false),
        ("0.97", 23, &[], false),
        ("0.97", 24, &[], true),
    ];
    let start = 16;
    for &(minimum, length, gaps, lasts) in cases {
        let end = start + length;
        let frames: Vec<_> = (0..end + 12)
            .map(|i| {
                let mut frame = split_frame((start..end).contains(&i) && !gaps.contains(&(i - start)));
                if length == 71 && (start + 20..start + 24).contains(&i) {
                    frame.faces.push(face(290., 100., 34., 0.95));
                }
                frame
            })
            .collect();
        let mut flags = vec!["--use-stack-crop"];
        if minimum != "3" {
            flags.extend(["--min-split-duration", minimum]);
        }
        let actual = render(HistorySmoothingVideoProcessor::new(), WINDOW, &flags, &frames, is_split).0;
        let expected: Vec<_> = (0..frames.len())
            .map(|i| lasts && (start + usize::from(gaps.contains(&71))..end).contains(&i))
            .collect();
        let wrong = actual.iter().zip(&expected).position(|(a, b)| a != b);
        assert_eq!(wrong, None, "{minimum}s, {length} frames, gaps {gaps:?}");
    }
}

#[test]
fn a_missed_detection_near_the_end_of_the_window_keeps_the_zero_setting_start() {
    // The window from frame 16 ends on frame 24, so only that gap delays the start.
    for (gap, start) in [(23, 16), (24, 17)] {
        let frames: Vec<_> = (0..110)
            .map(|i| {
                let mut frame = split_frame((16..100).contains(&i) && i != gap);
                // Without a pane change first, layout selection refuses the split itself.
                if (16..19).contains(&i) {
                    frame.faces.push(face(290., 100., 34., 0.95));
                }
                frame
            })
            .collect();
        for flags in [&["--use-stack-crop"][..], &["--use-stack-crop", "--min-split-duration", "0"]] {
            assert_eq!(layout_changes(flags, &frames), [start, 100], "gap {gap}, {flags:?}");
        }
    }
}

#[test]
fn a_letterbox_within_the_minimum_refuses_the_split() {
    use super::super::render_tests::render_frames;

    let frames: Vec<_> = (0..120)
        .map(|i| Input {
            centres: if i < 16 { vec![72.] } else { vec![72., 236.] },
            graphic: i >= 50,
            ..Input::empty()
        })
        .collect();
    let flags = ["--use-stack-crop", "--keep-text"];
    let history = HistorySmoothingVideoProcessor::new();
    let split = render_frames(history, SOURCE, RATE, WINDOW, &flags, &frames, is_split);
    assert_eq!(split[..50].iter().position(|&split| split), None);
}

#[test]
fn a_cut_and_eof_drain_short_splits_in_source_order() {
    let frames: Vec<_> = (0..120)
        .map(|i| Frame {
            cut: i == 60,
            ..split_frame(matches!(i, 16..60 | 76..120))
        })
        .collect();
    let pictures = render(
        HistorySmoothingVideoProcessor::new(), WINDOW, &["--use-stack-crop"], &frames,
        |picture| (picture.identity(), is_split(picture)),
    ).0;
    for (i, picture) in pictures.into_iter().enumerate() {
        assert_eq!(picture, (i, false));
    }
}

#[test]
fn extra_split_evidence_preserves_pans_departures_and_split_exits() {
    use super::super::render_tests::render_frames;

    let frames: Vec<_> = (0..212)
        .map(|i| {
            let mut frame = match i {
                0..16 | 75..90 => Input::subject(4.),
                16..40 | 90..99 => Input::empty(),
                40..57 => Input::subject(150.),
                // Far from the edge and the centre, so this return is confirmed
                // only after the departure starts, and cancels it.
                99..120 => Input::subject(100.),
                57..75 | 196.. => Input::subject(72.),
                _ => Input { centres: vec![72., 236.], ..Input::empty() },
            };
            frame.cut = i == 75;
            frame
        })
        .collect();
    let measure = |picture: Picture<'_>| {
        (picture.camera(SOURCE.0), picture.row(220).to_vec())
    };
    let render = |flags: &[&str]| {
        render_frames(HistorySmoothingVideoProcessor::new(), SOURCE, RATE, WINDOW, flags, &frames, measure)
    };
    let actual = render(&["--use-stack-crop"]);
    let baseline = render(&["--use-stack-crop", "--min-split-duration", "0"]);
    let wrong = actual.iter().zip(&baseline).position(|(a, b)| a != b);
    assert_eq!(wrong, None);
}

#[test]
fn modes_without_split_admission_keep_their_output_schedule_and_crops() {
    use super::super::render_tests::render_frames;

    struct ScheduledHistory<'a> {
        history: HistorySmoothingVideoProcessor,
        emitted: &'a mut Vec<usize>,
    }

    impl VideoProcessor for ScheduledHistory<'_> {
        fn uses_history(&self) -> bool {
            true
        }

        fn process_frame_with_smoothing(
            &mut self,
            image: &usls::Image,
            target: &ResolvedTarget,
            objects: &[&Hbb],
            cut: bool,
            args: &Args,
            sink: &mut VideoSink,
            timing: SmoothingTiming,
        ) -> Result<()> {
            self.history.process_frame_with_smoothing(image, target, objects, cut, args, sink, timing)?;
            self.emitted.push(sink.frame_count());
            Ok(())
        }

        fn finalize_processing(&mut self, args: &Args, sink: &mut VideoSink) -> Result<()> {
            self.history.finalize_processing(args, sink)
        }
    }

    let frames: Vec<_> = (0..48)
        .map(|i| match i {
            0..16 | 32.. => Input::subject(72.),
            _ => Input { centres: vec![72., 236.], ..Input::empty() },
        })
        .collect();
    let render = |flags: &[&str]| {
        let mut emitted = Vec::new();
        let history = ScheduledHistory { history: HistorySmoothingVideoProcessor::new(), emitted: &mut emitted };
        let pictures = render_frames(history, SOURCE, RATE, WINDOW, flags, &frames, |picture| {
            (picture.row(100).to_vec(), picture.row(220).to_vec())
        });
        (emitted, pictures)
    };
    for flags in [&["--use-stack-crop", "--no-follow"][..], &["--use-stack-crop", "--object", "person"], &[]] {
        let (schedule, pictures) = render(flags);
        let (baseline_schedule, baseline_pictures) = render(&[flags, &["--min-split-duration", "0"]].concat());
        assert_eq!(schedule, baseline_schedule, "{flags:?}");
        assert!(pictures == baseline_pictures, "{flags:?}");
    }
}
