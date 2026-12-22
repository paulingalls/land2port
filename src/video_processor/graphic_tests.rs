use super::render_tests::{Input, render_sequence};
use super::*;
use crate::history_smoothing_video_processor::HistorySmoothingVideoProcessor;
use crate::simple_smoothing_video_processor::SimpleSmoothingVideoProcessor;

const SOURCE: (u32, u32) = (192, 108);

#[test]
fn only_confirmed_graphics_survive_cuts_and_misses_in_the_encoded_video() {
    fn check(processor: impl VideoProcessor, rate: usize, window: usize, count: usize) {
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

        add("h..L.h...h.X");
        add("c");
        add(&"L".repeat(count + 2));
        add("c...");
        add(&"S".repeat(rate / 2));
        add(&"H".repeat(count));
        add("GsGGGGGG");
        add(&"S".repeat(count));
        add("C");
        add(&"H".repeat(count));
        add("GGsGc.h");
        add(&".".repeat(rate / 2));
        add("CH");
        add(&"H".repeat(count));
        add("GGc..h");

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

    for (rate, count) in [(12, 2), (24, 3)] {
        check(HistorySmoothingVideoProcessor::new(), rate, rate, count);
        check(SimpleSmoothingVideoProcessor::new(), rate, rate, count);
        check(SimpleSmoothingVideoProcessor::new(), rate, 0, count);
    }
}
