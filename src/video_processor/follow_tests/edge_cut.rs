use super::small_second::{is_split, scene};
use super::*;

const STACKED: &[&str] = &["--use-stack-crop"];
const IMMEDIATE: &[&str] = &["--use-stack-crop", "--smooth-duration", "0"];

fn rectangular_face(left: f32, top: f32, width: f32, height: f32) -> Hbb {
    Hbb::from_xywh(left, top, width, height)
        .with_name("face")
        .with_confidence(0.95)
}

#[test]
fn a_smaller_side_sliver_renders_like_the_larger_face_alone() {
    for (label, source, faces) in [
        (
            "left contact",
            SOURCE,
            vec![
                face(250., 90., 50., 0.95),
                rectangular_face(0., 54., 12., 72.),
            ],
        ),
        (
            "right inside margin",
            SOURCE,
            vec![
                face(70., 90., 50., 0.95),
                rectangular_face(307.4, 54., 12., 72.),
            ],
        ),
        (
            "inclusive margin and just under one third",
            SOURCE,
            vec![
                face(250., 90., 50., 0.95),
                rectangular_face(320. * 0.002, 54., 23.75, 72.),
            ],
        ),
        (
            "wider source with proportional inset",
            (640, 360),
            vec![
                face(500., 180., 100., 0.95),
                rectangular_face(1.2, 108., 24., 144.),
            ],
        ),
        (
            "pair left after dropping the smallest face",
            SOURCE,
            vec![
                face(250., 90., 50., 0.95),
                rectangular_face(0., 54., 12., 72.),
                face(140., 90., 11.5, 0.95),
            ],
        ),
    ] {
        let alone = vec![scene(vec![faces[0].clone()]); 12];
        let group: Vec<_> = (0..alone.len())
            .map(|i| {
                let mut faces = faces.clone();
                if i % 2 == 0 {
                    faces.reverse();
                }
                scene(faces)
            })
            .collect();
        let output_height = (source.1 as usize * 16 / 9) & !1;
        let pixels = |picture: Picture<'_>| -> Vec<u8> {
            (0..output_height)
                .flat_map(|y| picture.row(y).iter().copied())
                .collect()
        };
        let history = |frames: &[Frame]| {
            render_sized(
                source,
                HistorySmoothingVideoProcessor::new(),
                WINDOW,
                STACKED,
                frames,
                pixels,
            )
        };
        let simple = |window, flags, frames: &[Frame]| {
            render_sized(
                source,
                SimpleSmoothingVideoProcessor::new(),
                window,
                flags,
                frames,
                pixels,
            )
        };
        for (mode, single, (actual, _, selected)) in [
            ("history", history(&alone).0, history(&group)),
            (
                "simple",
                simple(WINDOW, STACKED, &alone).0,
                simple(WINDOW, STACKED, &group),
            ),
            (
                "immediate",
                simple(0, IMMEDIATE, &alone).0,
                simple(0, IMMEDIATE, &group),
            ),
        ] {
            let mut expected_selection: Vec<_> = faces.iter().map(|b| (b.cx(), b.cy())).collect();
            expected_selection.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(selected.len(), alone.len(), "{label}, {mode}");
            for mut selection in selected {
                selection.sort_by(|a, b| a.0.total_cmp(&b.0));
                assert_eq!(selection, expected_selection, "{label}, {mode}");
            }
            assert_eq!(actual.len(), alone.len(), "{label}, {mode}");
            assert!(
                actual == single,
                "{label}, {mode}: expected only the larger face's crop"
            );
        }
    }
}

#[test]
fn other_pairs_and_unreduced_groups_keep_their_stacked_layout() {
    let main = face(250., 90., 50., 0.95);
    let sliver = rectangular_face(0., 54., 12., 72.);
    let larger_sliver = rectangular_face(0., 50., 24., 80.);
    let other = face(250., 90., 40., 0.95);
    let middle = face(140., 90., 30., 0.95);
    let cases = [
        (
            "outside left margin",
            vec![main.clone(), rectangular_face(0.65, 54., 23.75, 72.)],
        ),
        (
            "outside right margin",
            vec![
                face(70., 90., 50., 0.95),
                rectangular_face(307.35, 54., 12., 72.),
            ],
        ),
        (
            "exactly one third",
            vec![main.clone(), rectangular_face(0., 54., 24., 72.)],
        ),
        (
            "larger sliver first",
            vec![larger_sliver.clone(), other.clone()],
        ),
        ("larger sliver last", vec![other, larger_sliver]),
        (
            // Without the sliver, these two fit in a single crop.
            "three stay three",
            vec![main.clone(), face(190., 90., 30., 0.95), sliver.clone()],
        ),
        (
            "four stay four",
            vec![main, middle, face(210., 90., 30., 0.95), sliver],
        ),
    ];
    for (label, faces) in cases {
        let picture = |frame, flags: &[&str]| {
            render(
                SimpleSmoothingVideoProcessor::new(),
                0,
                flags,
                &[frame],
                |picture| {
                    let pixels = (0..320)
                        .flat_map(|y| picture.row(y).iter().copied())
                        .collect::<Vec<_>>();
                    (is_split(picture), pixels)
                },
            )
            .0
        };
        let larger = faces
            .iter()
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .unwrap()
            .clone();
        let frame = scene(faces);
        let before = picture(frame.clone(), &["--use-stack-crop", "--no-follow"]);
        assert!(before[0].0, "{label}: baseline must exercise a split");
        assert!(
            before != picture(scene(vec![larger]), STACKED),
            "{label}: baseline must differ from a single crop"
        );
        assert!(
            picture(frame, STACKED) == before,
            "{label}: expected the original layout"
        );
    }
}

#[test]
fn an_opening_split_survives_a_departure_through_the_side() {
    // The 2:1 exit crosses both thresholds on the same frame.
    let first_single =
        [(34.2, 48.8, 24.), (29.6, 42.3, 25.)].map(|(width, height, exit_frames)| {
            let frames: Vec<_> = (0..70)
                .map(|i: usize| {
                    let left =
                        318. - width + i.saturating_sub(20) as f32 * (width + 2.) / exit_frames;
                    let visible_width = width.min(320. - left);
                    let mut faces = vec![face(90., 90., 50., 0.95)];
                    if visible_width >= 1.5 {
                        faces.push(rectangular_face(
                            left,
                            90. - height / 2.,
                            visible_width,
                            height,
                        ));
                    }
                    scene(faces)
                })
                .collect();
            let split = render(
                HistorySmoothingVideoProcessor::new(),
                RATE,
                STACKED,
                &frames,
                is_split,
            )
            .0;
            assert_eq!(split.len(), frames.len());
            split.iter().position(|&split| !split)
        });
    assert_eq!(
        first_single,
        [Some(34), Some(34)],
        "first single frame for 1.5:1 and 2:1 starting areas"
    );
}
