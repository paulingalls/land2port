use super::render_tests::{Input, render_sequence};
use super::*;
use crate::history_smoothing_video_processor::HistorySmoothingVideoProcessor;
use crate::simple_smoothing_video_processor::SimpleSmoothingVideoProcessor;

const SOURCE: (u32, u32) = (192, 108);

#[test]
fn only_confirmed_graphics_survive_cuts_and_misses_in_the_encoded_video() {
    // The frame identity holds 256 values, so the cases run as two videos.
    fn check(
        processor: impl VideoProcessor,
        rate: usize,
        window: usize,
        count: usize,
        shared_shots: bool,
    ) {
        let mut frames = Vec::new();
        let mut scores = Vec::new();
        let mut expected = Vec::new();
        let mut add = |sequence: &str| {
            for symbol in sequence.chars() {
                let mut frame = if matches!(symbol, 'S' | 's') {
                    Input::subject(48.)
                } else {
                    Input::empty()
                };
                frame.cut = matches!(symbol, 'C' | 'c' | 'X');
                frame.graphic = matches!(symbol, 'H' | 'h' | 'L' | 'X' | 'S' | 's');
                scores.push(if symbol == 'L' { 0.49 } else { 0.5 });
                expected.push(matches!(symbol, 'C' | 'G' | 'H' | 's'));
                frames.push(frame);
            }
        };

        if shared_shots {
            // A graphic that shares its shot stays cropped below one second, wherever it falls.
            add("X");
            add(&"h".repeat(rate - 2));
            add(&"S".repeat(rate / 2));
            add(&"h".repeat(rate - 1));
            // Subjects seen in only half the frames take longest to confirm its end.
            add("S");
            add(&".".repeat(rate.div_ceil(4) - count));
            add(&"S".repeat(count - 1));
            add(&"H".repeat(rate));
            // The long graphic is still held when the cut crops the short one after it.
            add(&"S".repeat(count));
            add(&"h".repeat(rate - 1));
            add("c");
            add(&"S".repeat(rate / 2));
            add(&"h".repeat(rate - 1));
        } else {
            add("h..L.h...h.X");
            add("c");
            add(&"L".repeat(count + 2));
            add("c...");
            add(&"S".repeat(rate / 2));
            add(&"H".repeat(count));
            add("GsGGGGGG");
            add(&"G".repeat(rate));
            add(&"S".repeat(count));
            add("C");
            add(&"H".repeat(count));
            add("GGsGc.h");
            add(&".".repeat(rate / 2));
            add("CH");
            add(&"H".repeat(count));
            add("GGc..h");

            let lookahead = rate / 2;
            // Confirmed on the last look-ahead frame: whole from the cut.
            add("C");
            add(&"G".repeat(lookahead - count - 1));
            add(&"H".repeat(count));
            // Confirmed one frame later: whole only from the first hit.
            add("c");
            add(&".".repeat(lookahead - count));
            add(&"H".repeat(rate));
            // Opening subjects keep their crop and do not help a later stray end the graphic.
            add("c");
            add(&"S".repeat(count));
            add(&"H".repeat(count));
            add("sG");
            add(&"G".repeat(rate));
        }

        let mut calls = Vec::new();
        let pictures = render_sequence(
            processor,
            SOURCE,
            rate,
            window,
            &["--keep-text"],
            &frames,
            |input, args| {
                let mut shot = GraphicShot::new(rate as f64);
                let mut out = Vec::new();
                for (index, ready) in input.into_iter().enumerate() {
                    out.extend(
                        shot.push(ready.frame, None, ready.is_graphic, args, |_| {
                            calls.push(index);
                            Ok(scores[index])
                        })
                        .unwrap(),
                    );
                }
                out.extend(shot.finish());
                out
            },
            |p| {
                let graphic = p.row(99)[54] < 10;
                if graphic {
                    assert!(p.row(68)[2] < 45 && p.row(68)[105] > 200);
                }
                let identity = if graphic {
                    p.graphic_identity(SOURCE.0)
                } else {
                    p.identity()
                };
                (graphic, identity)
            },
        );
        for (index, (graphic, identity)) in pictures.into_iter().enumerate() {
            assert_eq!(
                graphic, expected[index],
                "layout at frame {index}, {rate} fps, window {window}"
            );
            assert_eq!(
                identity, index,
                "identity at frame {index}, {rate} fps, window {window}"
            );
        }
        let eligible: Vec<_> = frames
            .iter()
            .enumerate()
            .filter(|(_, frame)| frame.graphic && frame.centres.is_empty())
            .map(|(index, _)| index)
            .collect();
        assert_eq!(calls, eligible);
    }

    for (rate, count) in [(6, 2), (12, 2), (24, 3)] {
        for shared_shots in [false, true] {
            let history = HistorySmoothingVideoProcessor::new();
            check(history, rate, rate, count, shared_shots);
            for window in [rate, 0] {
                let simple = SimpleSmoothingVideoProcessor::new();
                check(simple, rate, window, count, shared_shots);
            }
        }
    }
}

#[test]
fn prioritized_text_keeps_filtering_isolated_hits_in_history() {
    let mut frames: Vec<_> = (0..48).map(|_| Input::empty()).collect();
    frames[24].graphic = true;
    let letterboxed = render_sequence(
        HistorySmoothingVideoProcessor::new(),
        SOURCE,
        24,
        24,
        &["--keep-text", "--prioritize-text"],
        &frames,
        |input, _| input,
        |p| p.row(99)[54] < 10,
    );
    assert!(!letterboxed.contains(&true), "{letterboxed:?}");
}

#[test]
fn printed_people_leave_graphics_letterboxed_through_classifier_misses() {
    let frames: Vec<_> = (0..24)
        .map(|i| {
            let mut frame = Input::subject(48.);
            frame.graphic = true;
            frame.cut = i == 0;
            frame
        })
        .collect();
    let letterboxed = render_sequence(
        HistorySmoothingVideoProcessor::new(),
        SOURCE,
        12,
        12,
        &["--keep-text"],
        &frames,
        |input, args| {
            let mut shot = GraphicShot::new(12.);
            let mut out = Vec::new();
            for (i, mut ready) in input.into_iter().enumerate() {
                for object in &mut ready.frame.objects {
                    *object = object.clone().with_name("head");
                }
                out.extend(shot.push(ready.frame, None, true, args, |_| {
                    Ok(if (8..15).contains(&i) { 0.49 } else { 0.7 })
                }).unwrap());
            }
            out.extend(shot.finish());
            out
        },
        |p| p.row(99)[54] < 10,
    );
    assert!(letterboxed.iter().all(|&frame| frame), "{letterboxed:?}");
}

#[test]
fn head_mode_subjects_prevent_graphic_letterboxing() {
    let frames: Vec<_> = (0..8).map(|_| Input::subject(48.)).collect();
    let letterboxed = render_sequence(
        SimpleSmoothingVideoProcessor::new(),
        SOURCE,
        12,
        0,
        &["--object", "head", "--keep-text"],
        &frames,
        |input, args| {
            let mut shot = GraphicShot::new(12.);
            let mut out = Vec::new();
            for mut ready in input {
                for object in &mut ready.frame.objects {
                    *object = object.clone().with_name("head");
                }
                out.extend(shot.push(ready.frame, None, true, args, |_| Ok(0.7)).unwrap());
            }
            out.extend(shot.finish());
            out
        },
        |p| p.row(99)[54] < 10,
    );
    assert!(!letterboxed.contains(&true), "{letterboxed:?}");
}
