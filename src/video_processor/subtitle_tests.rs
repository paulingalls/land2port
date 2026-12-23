use super::render_tests::{Input, render_sequence};
use super::*;
use crate::history_smoothing_video_processor::HistorySmoothingVideoProcessor;
use crate::subtitles::{Centre, Line, Scan};

const SOURCE: (u32, u32) = (192, 108);

fn line(x: f32, y: f32, width: f32) -> Line {
    Line {
        centre: Centre(x, y),
        width,
        height: 0.05,
    }
}

fn pair(x: f32) -> Vec<Line> {
    vec![line(x, 0.86, 0.24), line(x, 0.80, 0.32)]
}

type Part<'a> = (&'a str, bool, &'a [Vec<Line>]);

fn check_shots(shots: &[Part], source_times: Option<&[f64]>) {
    check_parts(shots, |_| true, source_times);
}

fn check_parts(shots: &[Part], starts_shot: fn(usize) -> bool, source_times: Option<&[f64]>) {
    let inputs: Vec<_> = shots
        .iter()
        .enumerate()
        .flat_map(|(shot, (_, _, samples))| {
            samples.iter().enumerate().map(move |(sample, _)| {
                let mut frame = Input::subject(78.);
                frame.cut = shot != 0 && sample == 0 && starts_shot(shot);
                frame
            })
        })
        .collect();
    let samples: Vec<_> = shots
        .iter()
        .flat_map(|(_, _, samples)| samples.iter())
        .collect();
    let pictures = render_sequence(
        HistorySmoothingVideoProcessor::new(),
        SOURCE,
        1,
        1,
        &["--keep-text"],
        &inputs,
        |mut frames, _| {
            let mut scan = Scan::new();
            for (index, (ready, sample)) in frames.iter().zip(samples).enumerate() {
                let time = source_times.map_or(index as f64, |times| times[index]);
                scan.observe(time, ready.frame.is_cut, || Ok(sample.clone()))
                    .unwrap();
            }
            let mut layouts = scan.finish();
            for ready in &mut frames {
                apply_subtitle_layout(ready, &mut layouts).unwrap();
            }
            frames
        },
        |picture| {
            let whole = picture.row(99)[54] < 10;
            let identity = if whole {
                assert!(picture.row(68)[2] < 45 && picture.row(68)[105] > 200);
                picture.graphic_identity(SOURCE.0)
            } else {
                picture.identity()
            };
            (whole, identity)
        },
    );
    let expected: Vec<_> = shots
        .iter()
        .flat_map(|&(name, whole, samples)| samples.iter().map(move |_| (name, whole)))
        .collect();
    assert_eq!(pictures.len(), expected.len());
    for (index, ((whole, identity), (name, expected))) in
        pictures.into_iter().zip(expected).enumerate()
    {
        assert_eq!(whole, expected, "{name}, frame {index}");
        assert_eq!(identity, index, "{name}, frame {index}");
    }
}

#[test]
fn off_centre_pair_supplies_anchors_to_earlier_and_later_shots() {
    check_shots(
        &[
            (
                "earlier upper line and unrelated text",
                true,
                &[vec![line(0.65, 0.80, 0.24), line(0.20, 0.86, 0.16)]],
            ),
            ("plain cut", false, &[vec![]]),
            (
                "late off-centre pair and gap",
                true,
                &[
                    vec![],
                    vec![],
                    vec![],
                    pair(0.65),
                    pair(0.65),
                    pair(0.65),
                    vec![],
                ],
            ),
            ("later lower line", true, &[vec![line(0.65, 0.86, 0.32)]]),
            (
                "same height, different centre",
                false,
                &[vec![line(0.43, 0.80, 0.24)]],
            ),
            (
                "same centre, different height",
                false,
                &[vec![line(0.65, 0.70, 0.24)]],
            ),
        ],
        None,
    );
}

#[test]
fn straps_transient_pairs_cut_pairs_and_drifting_pairs_stay_cropped() {
    let strap = vec![line(0.36, 0.80, 0.32), line(0.32, 0.86, 0.24)];
    // The nearly centred strap shares a left edge and would pass the centre check.
    let nearly_centred_strap = vec![line(0.36, 0.80, 0.32), line(0.35, 0.86, 0.30)];
    let staggered = vec![line(0.36, 0.80, 0.32), line(0.40, 0.86, 0.24)];
    let apart = vec![line(0.40, 0.66, 0.32), line(0.40, 0.86, 0.24)];
    check_shots(
        &[
            (
                "confirmed pair",
                true,
                &[pair(0.65), pair(0.65), pair(0.65)],
            ),
            (
                "left-aligned strap",
                false,
                &[strap.clone(), strap.clone(), strap],
            ),
            (
                "nearly centred strap",
                false,
                &[
                    nearly_centred_strap.clone(),
                    nearly_centred_strap.clone(),
                    nearly_centred_strap,
                ],
            ),
            (
                "adjacent lines sharing neither centre nor left edge",
                false,
                &[staggered.clone(), staggered.clone(), staggered],
            ),
            (
                "left-aligned strap at a confirmed line",
                false,
                &[vec![line(0.65, 0.80, 0.32), line(0.60, 0.86, 0.22)]],
            ),
            ("one sample", false, &[vec![], pair(0.47), vec![]]),
            (
                "one sample with only its lower line confirmed",
                false,
                &[vec![line(0.65, 0.80, 0.32), line(0.65, 0.74, 0.24)]],
            ),
            (
                "one sample with only its upper line confirmed",
                false,
                &[vec![line(0.65, 0.86, 0.32), line(0.65, 0.92, 0.24)]],
            ),
            ("two samples", false, &[pair(0.37), pair(0.37)]),
            (
                "miss between samples",
                false,
                &[pair(0.40), pair(0.40), vec![], pair(0.40)],
            ),
            ("first half of cut", false, &[pair(0.43), pair(0.43)]),
            ("second half of cut", false, &[pair(0.43), pair(0.43)]),
            (
                "centred lines too far apart",
                false,
                &[apart.clone(), apart.clone(), apart],
            ),
            ("slow drift", false, &[pair(0.51), pair(0.514), pair(0.518)]),
        ],
        None,
    );
}

#[test]
fn uneven_frame_times_cannot_confirm_a_pair_seen_for_under_two_seconds() {
    check_shots(
        &[(
            "short position on uneven timestamps",
            false,
            &[vec![], pair(0.65), pair(0.65), pair(0.65), vec![]],
        )],
        Some(&[0., 1.75, 2., 3., 4.]),
    );
}

#[test]
fn a_shot_shorter_than_the_sampling_interval_is_read_at_its_cut() {
    check_shots(
        &[
            (
                "confirmed pair",
                true,
                &[pair(0.65), pair(0.65), pair(0.65)],
            ),
            ("brief line", true, &[vec![line(0.65, 0.86, 0.32)]]),
            ("brief pair", true, &[pair(0.65)]),
        ],
        Some(&[0., 1., 2., 2.5, 3.]),
    );
}

#[test]
fn a_plain_shot_under_a_second_between_subtitled_shots_does_not_flash() {
    check_shots(
        &[
            ("brief opening", false, &[vec![]]),
            ("subtitles", true, &[pair(0.65), pair(0.65), pair(0.65)]),
            ("blurred transition", true, &[vec![]]),
            ("more subtitles", true, &[pair(0.65)]),
            ("brief ending", false, &[vec![]]),
        ],
        Some(&[0., 0.5, 1.5, 2.5, 3., 3.5, 4.]),
    );
}

#[test]
fn a_brief_plain_shot_after_a_cropped_ending_stays_cropped() {
    let times: Vec<_> = (0..=20).map(f64::from).chain([20.5]).collect();
    check_parts(
        &[
            ("subtitles", true, &[pair(0.65), pair(0.65), pair(0.65)]),
            ("long ending", false, &vec![vec![]; 17]),
            ("brief plain shot", false, &[vec![]]),
            ("more subtitles", true, &[pair(0.65)]),
        ],
        |part| part >= 2,
        Some(&times),
    );
}

#[test]
fn a_long_stretch_without_subtitles_is_cropped_inside_one_shot() {
    // Wipes and dissolves join separate shots without a cut.
    let plain = |samples: usize| vec![vec![]; samples];
    let lines = [pair(0.65), pair(0.65), pair(0.65)];
    let with_lead_in = [vec![vec![]], lines.to_vec()].concat();
    check_parts(
        &[
            ("long opening", false, &plain(16)),
            ("subtitles and the second before", true, &with_lead_in),
            ("pause", true, &plain(14)),
            ("subtitles after a pause", true, &lines),
            ("long middle", false, &plain(16)),
            ("subtitles after a long gap", true, &with_lead_in),
            ("long ending", false, &plain(16)),
            ("short opening after the cut", true, &plain(14)),
            ("subtitles", true, &lines),
            ("short ending", true, &plain(14)),
        ],
        |part| part == 7,
        None,
    );
}

#[test]
fn frames_up_to_the_next_sample_stay_whole_before_a_long_stretch() {
    let lines = [pair(0.65), pair(0.65), pair(0.65)];
    let times: Vec<_> = [0., 1., 2., 2.5]
        .into_iter()
        .chain((3..=19).map(f64::from))
        .collect();
    check_parts(
        &[
            ("subtitles", true, &lines),
            ("frame between samples", true, &[vec![]]),
            ("long ending", false, &vec![vec![]; 17]),
        ],
        |_| false,
        Some(&times),
    );
}
