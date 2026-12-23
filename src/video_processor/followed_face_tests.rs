use super::render_tests::{Input, render_sequence};
use super::*;
use crate::simple_smoothing_video_processor::SimpleSmoothingVideoProcessor;
use argh::FromArgs;
use video_rs::ffmpeg::Rational;

const SOURCE: (u32, u32) = (320, 108);

type ScoredFrame<'a> = (i64, bool, &'a [(f32, f32)]);

#[derive(Debug, PartialEq)]
struct Rendered {
    camera: f32,
    identity: usize,
    split_subjects: bool,
}

fn scored(
    flags: &[&str],
    time_base: Rational,
    frames: &[ScoredFrame<'_>],
    stateless: bool,
) -> (Vec<Vec<f32>>, Vec<Rendered>) {
    let inputs: Vec<_> = frames
        .iter()
        .map(|&(_, cut, faces)| Input {
            centres: faces.iter().map(|&(x, _)| x).collect(),
            cut,
            ..Input::empty()
        })
        .collect();
    let mut selected = Vec::new();
    let pictures = render_sequence(
        SimpleSmoothingVideoProcessor::new(),
        SOURCE,
        60,
        0,
        flags,
        &inputs,
        |input, args| {
            let mut followed = FollowedFaces::new(time_base);
            let mut still = StillFaces::new(60.);
            let mut ready = Vec::new();
            for (input, &(pts, cut, boxes)) in input.into_iter().zip(frames) {
                let mut detection = usls::Y::default();
                for &(x, score) in boxes {
                    detection.hbbs.push(
                        usls::Hbb::from_xywh(x - 12., SOURCE.1 as f32 / 2., 24., 24.)
                            .with_name(&args.object)
                            .with_confidence(score),
                    );
                }
                let image = input.frame.image;
                let frame = if stateless {
                    let objects = video_processor_utils::extract_objects_above_threshold(
                        &detection,
                        &args.object,
                        args.object_prob_threshold,
                    )
                    .into_iter()
                    .cloned()
                    .collect();
                    DetectedFrame {
                        image,
                        detection,
                        objects,
                        is_cut: cut,
                    }
                } else {
                    DetectedFrame::new(image, detection, cut, args, &mut followed, pts, Some(|_: &usls::Image| Ok(Vec::new()))).unwrap()
                };
                if args.object == "face" {
                    ready.extend(still.push(frame, args));
                } else {
                    ready.push(frame);
                }
            }
            ready.extend(still.finish());
            ready
                .into_iter()
                .map(|frame| {
                    selected.push(frame.objects.iter().map(usls::Hbb::cx).collect());
                    GraphicFrame {
                        frame,
                        text: None,
                        is_graphic: false,
                    }
                })
                .collect()
        },
        |picture| Rendered {
            camera: picture.camera(SOURCE.0),
            identity: picture.identity(),
            // At separation the source stripes are at x=120 and x=200 in
            // opposite halves of the 320px source, at y=64..75.
            split_subjects: picture.row(62)[78..84].iter().any(|&y| y > 225)
                && picture.row(158)[24..30].iter().any(|&y| y > 225),
        },
    );
    (selected, pictures)
}

fn camera_near(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 3.,
        "camera at {actual}, expected {expected}"
    );
}

#[test]
fn only_a_matching_face_can_use_the_inclusive_continuation_limit() {
    for (threshold, admission, limit) in [
        ("0.75", 0.75, 0.50),
        ("0.8", 0.8, 0.8_f32 * 2. / 3.),
        ("0.4", 0.4, 0.4_f32 * 2. / 3.),
        ("0.30", 0.30, 0.20),
    ] {
        let flags = ["--use-stack-crop", "--object-prob-threshold", threshold];
        let (faces, pictures) = scored(
            &flags,
            (1, 60).into(),
            &[
                (0, false, &[(65., limit), (250., limit)]),
                (1, false, &[(65., admission), (74., limit), (250., limit)]),
                (16, false, &[(65., admission), (74., limit), (250., limit)]),
                (17, false, &[(81., limit), (85., limit), (250., limit)]),
                (18, false, &[(97., limit), (106., admission)]),
                (19, false, &[(130., f32::from_bits(limit.to_bits() - 1))]),
                (20, false, &[(240., admission)]),
                (21, true, &[(50., limit), (150., limit), (240., limit)]),
            ],
            false,
        );
        assert_eq!(
            faces,
            [
                vec![],
                vec![65.],
                vec![65.],
                vec![81.],
                vec![106.],
                vec![],
                vec![240.],
                vec![]
            ],
            "admission at {threshold}"
        );
        camera_near(pictures[3].camera, 81.);
        camera_near(pictures[7].camera, 160.);
        if threshold == "0.30" {
            let args = Args::from_args(&["land2port"], &flags).unwrap();
            assert!(config::build_config(&args).unwrap().class_confs()[0] <= limit);
        }
    }
}

#[test]
fn a_face_holds_the_crop_only_after_a_quarter_second_of_full_confidence() {
    for (seen, kept) in [(0, false), (14, false), (15, true)] {
        let (faces, pictures) = scored(
            &[],
            (1, 60).into(),
            &[
                (0, false, &[(65., 0.9)]),
                (7, false, &[(65., 0.5)]),
                (
                    seen.max(8),
                    false,
                    &[(65., if seen > 0 { 0.9 } else { 0.5 })],
                ),
                (30, false, &[(85., 0.5)]),
                (31, false, &[(250., 0.75)]),
            ],
            false,
        );
        assert_eq!(faces[1], Vec::<f32>::new(), "one sighting must not follow");
        assert_eq!(
            faces[3],
            if kept { vec![85.] } else { vec![] },
            "seen={seen}"
        );
        camera_near(pictures[3].camera, if kept { 85. } else { 65. });
        assert_eq!(faces[4], vec![250.]);
    }
}

#[test]
fn a_chance_face_beside_a_followed_one_does_not_continue_on_weak_evidence() {
    let (faces, _) = scored(
        &["--use-stack-crop"],
        (1, 60).into(),
        &[
            (0, false, &[(65., 0.9)]),
            (15, false, &[(65., 0.9)]),
            (20, false, &[(65., 0.9), (250., 0.9)]),
            (25, false, &[(65., 0.5), (250., 0.5)]),
        ],
        false,
    );
    assert_eq!(faces[2], vec![65., 250.]);
    assert_eq!(faces[3], vec![65.]);
}

#[test]
fn a_cut_forgets_a_face_at_its_predicted_position() {
    for cut in [false, true] {
        let (faces, pictures) = scored(
            &[],
            (1, 60).into(),
            &[
                (0, false, &[(55., 0.9)]),
                (15, false, &[(70., 0.9)]),
                (30, cut, &[(85., 0.5)]),
            ],
            false,
        );
        assert_eq!(faces[2], if cut { vec![] } else { vec![85.] }, "cut={cut}");
        camera_near(pictures[2].camera, if cut { 160. } else { 85. });
    }
}

#[test]
fn a_missing_face_has_an_inclusive_quarter_second_on_the_source_clock() {
    for (base, start, interval, missing, gap, kept) in [
        (1000, 0, 50, 133, 249, true),
        (1000, 0, 50, 133, 250, true),
        (1000, 0, 50, 133, 251, false),
        // These starts expose rounding above 0.25 when absolute ticks are converted to seconds.
        (15360, 3840, 256, 1536, 3840, true),
        (15360, 4352, 256, 1536, 3840, true),
        (15360, 4864, 256, 1536, 3840, true),
    ] {
        let returned = 65. + 10. * gap as f32 / interval as f32;
        let (faces, pictures) = scored(
            &[],
            (1, base as i32).into(),
            &[
                (start - base / 4, false, &[(55., 0.9)]),
                (start, false, &[(55., 0.9)]),
                (start + interval, false, &[(65., 0.9)]),
                (start + interval + missing, false, &[]),
                (start + interval + gap, false, &[(returned, 0.5)]),
                (start + interval + gap + 1, false, &[(250., 0.75)]),
            ],
            false,
        );
        assert_eq!(
            faces[4],
            if kept { vec![returned] } else { vec![] },
            "base={base}, start={start}, gap={gap}"
        );
        camera_near(pictures[4].camera, if kept { returned } else { 65. });
        assert_eq!(faces[5], vec![250.]);
    }
}

#[test]
fn consecutive_observations_can_span_a_long_frame() {
    let (faces, _) = scored(
        &[],
        (1, 1000).into(),
        &[
            (0, false, &[(60., 0.75)]),
            (400, false, &[(60., 0.75)]),
            (800, false, &[(70., 0.50)]),
        ],
        false,
    );
    assert_eq!(faces, [vec![60.], vec![60.], vec![70.]]);
}

#[test]
fn a_faint_face_of_another_size_or_height_is_not_the_followed_one() {
    let args = Args::from_args(&["land2port"], &[]).unwrap();
    // Same column as the followed 24px face: matching, over twice the size, and below it.
    let kept = [(24., 60.), (50., 60.), (24., 90.)].map(|(size, y)| {
        let mut followed = FollowedFaces::new((1, 60).into());
        let mut select = |pts, size: f32, y, score| {
            let mut detection = usls::Y::default();
            detection.hbbs.push(
                usls::Hbb::from_xywh(65. - size / 2., y - size / 2., size, size)
                    .with_name("face")
                    .with_confidence(score),
            );
            followed.select(&detection, &args, pts, false, None::<fn() -> Result<Vec<usls::Hbb>>>).unwrap().len()
        };
        assert_eq!(select(0, 24., 60., 0.9), 1);
        assert_eq!(select(15, 24., 60., 0.9), 1);
        select(16, size, y, 0.5)
    });
    assert_eq!(kept, [1, 0, 0]);
}

#[test]
fn a_crossing_does_not_count_one_observation_twice() {
    let (faces, pictures) = scored(
        &["--use-stack-crop"],
        (1, 60).into(),
        &[
            (0, false, &[(100., 0.9), (220., 0.9)]),
            (15, false, &[(100., 0.9), (220., 0.9)]),
            (16, false, &[(200., 0.9), (120., 0.9)]),
            (17, false, &[(140., 0.5), (180., 0.5)]),
            (18, false, &[(160., 0.5)]),
            (19, false, &[(140., 0.5), (180., 0.5)]),
            (20, false, &[(120., 0.5), (200., 0.5)]),
        ],
        false,
    );
    assert_eq!(
        faces,
        [
            vec![100., 220.],
            vec![100., 220.],
            vec![200., 120.],
            vec![140., 180.],
            vec![160.],
            vec![140., 180.],
            vec![120., 200.],
        ]
    );
    camera_near(pictures[4].camera, 160.);
    assert!(
        pictures[6].split_subjects,
        "separated faces disappeared from the rendered crop"
    );
}

#[test]
fn disabled_and_non_face_modes_render_the_stateless_selection() {
    for flags in [
        &["--no-follow", "--object-prob-threshold", "0.20"][..],
        &["--object", "person", "--object-prob-threshold", "0.20"][..],
    ] {
        let frames: &[ScoredFrame<'_>] = &[
            (0, false, &[(65., 0.9)]),
            (1, false, &[(80., 0.14)]),
            (2, false, &[(115., 0.19)]),
            (3, false, &[(190., 0.20)]),
        ];
        let reference = scored(flags, (1, 60).into(), frames, true);
        assert_eq!(reference.0, [vec![65.], vec![], vec![], vec![190.]]);
        assert_eq!(scored(flags, (1, 60).into(), frames, false), reference);
        let args = Args::from_args(&["land2port"], flags).unwrap();
        assert_eq!(
            config::build_config(&args).unwrap().class_confs(),
            usls::Config::yolo().class_confs()
        );
    }
}
