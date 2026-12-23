use super::{HistorySmoothingVideoProcessor, SimpleSmoothingVideoProcessor, VideoProcessor};
use crate::video_processor::render_tests::{Input, Picture, render_sequence};
use image::{Rgb, RgbImage};
use usls::Hbb;

const WINDOW: usize = 8;
const LUMA: [u8; 3] = [150, 200, 250];

#[derive(Clone, Copy, Debug)]
enum Layout {
    SingleLeft,
    SingleRight,
    Halves(usize),
    Together,
}

impl Layout {
    fn top_count(self) -> usize {
        match self {
            Self::SingleLeft => 1,
            Self::SingleRight => 2,
            Self::Halves(count) => count,
            Self::Together => 3,
        }
    }

    fn seam(self, height: usize) -> usize {
        match self {
            Self::SingleLeft => height * 10 / 16,
            Self::SingleRight => height * 6 / 16,
            Self::Halves(_) => height / 2,
            Self::Together => height * 13 / 16,
        }
    }

    fn pane_width(self, pane: usize) -> f32 {
        match (self, pane) {
            (Self::Halves(_), _) => 96.,
            (Self::Together, _) => 81.,
            (Self::SingleLeft, 0) | (Self::SingleRight, 1) => 77.76,
            _ => 129.6,
        }
    }
}

#[derive(Clone, Copy)]
struct Frame {
    centres: [f32; 3],
    rows: [f32; 3],
    widths: [f32; 3],
    heights: [f32; 3],
    visible: [bool; 3],
    stray: bool,
    shown_twice: Option<usize>,
    cut: bool,
    layout: Option<Layout>,
}

fn frame(centres: [f32; 3], widths: [f32; 3], layout: Layout) -> Frame {
    Frame {
        centres,
        rows: [54.; 3],
        widths,
        heights: [10.; 3],
        visible: [true; 3],
        stray: false,
        shown_twice: None,
        cut: false,
        layout: Some(layout),
    }
}

fn check(scale: u32, frames: &[Frame]) {
    render(HistorySmoothingVideoProcessor::new(), WINDOW, scale, frames);
    render(SimpleSmoothingVideoProcessor::new(), WINDOW, scale, frames);
    render(SimpleSmoothingVideoProcessor::new(), 0, scale, frames);
}

fn render(processor: impl VideoProcessor, window: usize, scale: u32, frames: &[Frame]) {
    let (width, height) = (192 * scale, 108 * scale);
    let scale = scale as f32;
    let inputs: Vec<_> = frames
        .iter()
        .map(|f| Input {
            cut: f.cut,
            ..Input::empty()
        })
        .collect();
    let mut index = 0;
    render_sequence(
        processor,
        (width, height),
        24,
        window,
        &["--use-stack-crop"],
        &inputs,
        |mut input, _| {
            for (index, (ready, fixture)) in input.iter_mut().zip(frames).enumerate() {
                let order = if index % 2 == 0 { [0, 1, 2] } else { [2, 0, 1] };
                ready.frame.objects = order
                    .into_iter()
                    .filter(|&i| fixture.visible[i])
                    .map(|i| {
                        Hbb::from_cxcywh(
                            fixture.centres[i] * scale,
                            fixture.rows[i] * scale,
                            fixture.widths[i] * scale,
                            fixture.heights[i] * scale,
                        )
                    })
                    .chain(fixture.stray.then(|| {
                        Hbb::from_cxcywh(110. * scale, 90. * scale, 8. * scale, 8. * scale)
                    }))
                    .collect();
                ready.frame.image = usls::Image::from(RgbImage::from_fn(width, height, |x, y| {
                    // The background ramp resets at each pane boundary.
                    let mut value = 20 + (100 * y / height) as u8;
                    for (i, &luma) in LUMA.iter().enumerate() {
                        if (y as f32 / scale - fixture.rows[i]).abs() < 7.
                            && (x as f32 / scale - fixture.centres[i]).abs()
                                < fixture.widths[i] / 2. - 1.
                        {
                            value = luma;
                        }
                    }
                    Rgb([value; 3])
                }));
            }
            input
        },
        |picture| {
            if let Some(layout) = frames[index].layout {
                assert_layout(
                    &picture,
                    width,
                    height,
                    layout,
                    &frames[index],
                    (window, index),
                );
            }
            index += 1;
        },
    );
    assert_eq!(index, frames.len());
}

fn assert_layout(
    picture: &Picture<'_>,
    width: u32,
    height: u32,
    layout: Layout,
    frame: &Frame,
    location: (usize, usize),
) {
    let output_height = (height as usize * 16 / 9) & !1;
    let row_level = |row| {
        let pixels = picture.row(row);
        pixels.iter().map(|&p| i32::from(p)).sum::<i32>() / pixels.len() as i32
    };
    let expected_seam = layout.seam(output_height);
    let actual_seam = (1..output_height)
        .max_by_key(|&row| row_level(row - 1) - row_level(row))
        .unwrap();
    assert!(
        actual_seam.abs_diff(expected_seam) <= 1,
        "window/frame {location:?}: {layout:?} needs seam {expected_seam}, got {actual_seam}"
    );
    for (pane, rows) in [0..expected_seam, expected_seam..output_height]
        .into_iter()
        .enumerate()
    {
        let mut peaks = vec![0; height as usize];
        for y in rows {
            for (peak, &pixel) in peaks.iter_mut().zip(picture.row(y)) {
                *peak = (*peak).max(pixel);
            }
        }
        for (face, &luma) in LUMA.iter().enumerate() {
            let extent = peaks.iter().filter(|&&p| p.abs_diff(luma) <= 15).count();
            let source_marker_width = frame.widths[face] - 2.;
            let scale = width as f32 / 192.;
            let expected = source_marker_width * height as f32 / layout.pane_width(pane);
            let assigned = (face < layout.top_count()) == (pane == 0)
                || frame.shown_twice == Some(face);
            let tolerance = if assigned { 5. } else { 4. } * scale;
            let whole = extent as f32 >= expected - tolerance;
            assert_eq!(
                whole, assigned,
                "window/frame {location:?}: {layout:?}, pane {pane}, face {face}, marker width {extent}"
            );
        }
    }
}

#[test]
fn size_ratio_changes_keep_the_arrangement() {
    // Halves show each face once here, so only memory keeps the unequal split.
    let small = frame([30., 78., 163.], [12., 16., 10.], Layout::SingleLeft);
    let large = Frame {
        widths: [12., 32., 10.],
        ..small
    };
    let frames = [vec![small; 10], vec![large; 10], vec![small; 6]].concat();
    check(1, &frames);
}

#[test]
fn spacing_and_end_area_changes_keep_the_arrangement() {
    let start = frame([20., 74., 174.], [12., 24., 10.], Layout::SingleLeft);
    let spacing = Frame {
        centres: [20., 69., 174.],
        ..start
    };
    let area = Frame {
        widths: [10., 24., 12.],
        ..start
    };
    check(
        1,
        &[vec![start; 10], vec![spacing; 10], vec![area; 10]].concat(),
    );

    // The unequal split would also show each face once, so only spacing rules it out.
    let halves = frame([40., 76., 156.], [12., 16., 10.], Layout::Halves(2));
    let even = Frame {
        centres: [40., 81., 156.],
        ..halves
    };
    check(1, &[vec![halves; 10], vec![even; 10]].concat());
}

#[test]
fn fresh_asymmetric_layout_avoids_a_duplicate_regardless_of_size() {
    let left = frame([40., 96., 152.], [12., 32., 10.], Layout::SingleLeft);
    let right = frame([40., 96., 152.], [10., 32., 12.], Layout::SingleRight);
    let other = frame([66., 96., 163.], [14., 12., 10.], Layout::SingleRight);
    check(
        2,
        &[
            vec![left; 10],
            vec![Frame { cut: true, ..right }],
            vec![right; 9],
            vec![Frame { cut: true, ..other }],
            vec![other; 5],
        ]
        .concat(),
    );
}

#[test]
fn infeasible_asymmetric_layouts_use_halves() {
    let halves = Frame {
        heights: [1., 8., 8.],
        ..frame([40., 125., 170.], [80., 10., 10.], Layout::Halves(1))
    };
    check(2, &[halves; 12]);
}

#[test]
fn arrangement_returns_after_partial_and_complete_detection_loss() {
    let before = frame([40., 96., 152.], [12., 16., 10.], Layout::SingleLeft);
    let after = Frame {
        widths: [10., 16., 12.],
        ..before
    };
    let partial = Frame {
        visible: [true, false, true],
        layout: None,
        ..before
    };
    let empty = Frame {
        visible: [false; 3],
        layout: None,
        ..before
    };
    check(
        1,
        &[
            vec![before; 10],
            vec![partial; 4],
            vec![after; 8],
            vec![empty; 4],
            vec![after; 8],
        ]
        .concat(),
    );
}

#[test]
fn arrangement_returns_after_a_stray_fourth_face_or_a_close_group() {
    let before = frame([40., 96., 152.], [12., 16., 10.], Layout::SingleLeft);
    let after = Frame {
        widths: [10., 16., 12.],
        ..before
    };
    let stray = Frame {
        stray: true,
        layout: None,
        ..before
    };
    let close = Frame {
        centres: [71., 96., 121.],
        layout: None,
        ..before
    };
    for gap in [stray, close] {
        check(1, &[vec![before; 10], vec![gap; 4], vec![after; 8]].concat());
    }
}

#[test]
fn arrangement_changes_when_people_no_longer_fit() {
    let before = frame([40., 96., 152.], [12., 16., 10.], Layout::SingleLeft);
    let after = frame([22., 65., 185.], [12., 32., 10.], Layout::SingleRight);
    check(1, &[vec![before; 10], vec![after; 10]].concat());

    let neither_fits = Frame {
        heights: [1., 8., 8.],
        ..frame([40., 125., 170.], [80., 10., 10.], Layout::Halves(1))
    };
    check(1, &[vec![before; 10], vec![neither_fits; 10]].concat());
}

#[test]
fn held_halves_give_way_when_they_repeat_or_cut_a_face() {
    let halves = frame([30., 68., 163.], [12., 16., 10.], Layout::Halves(2));
    let repeated = frame([40., 96., 152.], [12., 16., 10.], Layout::SingleLeft);
    let cut_off = frame([8., 94., 186.], [12., 20., 10.], Layout::SingleLeft);
    for after in [repeated, cut_off] {
        check(1, &[vec![halves; 10], vec![after; 10]].concat());
    }
}

#[test]
fn held_unequal_split_changes_when_only_the_other_shows_each_face_once() {
    let before = frame([40., 96., 152.], [12., 16., 10.], Layout::SingleLeft);
    let after = frame([66., 96., 163.], [14., 12., 10.], Layout::SingleRight);
    check(1, &[vec![before; 10], vec![after; 10]].concat());
}

#[test]
fn held_unequal_split_stays_when_no_other_layout_avoids_the_repeat() {
    let before = frame([40., 96., 152.], [12., 16., 10.], Layout::SingleLeft);
    // Halves would become a single crop and drop two people of similar size.
    let similar = frame([62., 96., 132.], [13., 28., 12.], Layout::SingleLeft);
    // Leaning in crosses the size limit for a fresh choice, and back.
    let leaning = frame([62., 96., 132.], [13., 32., 12.], Layout::SingleLeft);
    // Halves would repeat the middle face instead.
    let dominant = Frame {
        heights: [32., 10., 10.],
        ..frame([83., 138., 182.], [32., 28., 12.], Layout::SingleLeft)
    };
    let [similar, leaning, dominant] = [similar, leaning, dominant].map(|after| Frame {
        shown_twice: Some(0),
        ..after
    });
    for after in [
        [similar, leaning, similar].map(|frame| [frame; 4]).concat(),
        vec![dominant; 10],
    ] {
        check(1, &[vec![before; 10], after].concat());
    }
}

#[test]
fn held_unequal_split_that_shows_each_face_once_outlasts_a_dominant_face() {
    let before = frame([40., 96., 152.], [12., 16., 10.], Layout::SingleLeft);
    // Halves would be near duplicates, which become a single crop.
    let dominant = Frame {
        heights: [48., 12., 20.],
        ..frame([28., 97., 113.], [16., 10., 12.], Layout::SingleLeft)
    };
    check(1, &[vec![before; 10], vec![dominant; 10]].concat());
}

#[test]
fn a_held_split_keeps_two_large_faces_when_the_third_shrinks() {
    let before = frame([40., 96., 152.], [12., 16., 10.], Layout::SingleLeft);
    let [two_large, third_smaller] = [6., 4.].map(|height| Frame {
        heights: [22., 10., height],
        shown_twice: Some(0),
        ..frame([62., 96., 132.], [13., 28., 12.], Layout::SingleLeft)
    });
    check(
        1,
        &[vec![before; 10], vec![two_large; 6], vec![third_smaller; 6]].concat(),
    );
}

#[test]
fn held_unequal_split_that_repeats_a_face_gives_way_to_todays_halves() {
    let before = frame([40., 96., 152.], [12., 16., 10.], Layout::SingleLeft);
    // Both unequal splits repeat a face, but halves show each face once.
    let halves = frame([60., 102., 132.], [12., 12., 10.], Layout::Halves(1));
    // Halves would be near duplicates, which become a single crop.
    let single = Frame {
        heights: [10., 12.4, 10.],
        ..frame([62., 96., 132.], [12., 32., 12.], Layout::Together)
    };
    for after in [halves, single] {
        check(1, &[vec![before; 10], vec![after; 10]].concat());
    }
}

#[test]
fn a_pair_too_far_apart_vertically_does_not_share_a_pane() {
    let apart = Frame {
        rows: [10., 10., 98.],
        ..frame([40., 90., 152.], [12., 16., 10.], Layout::SingleRight)
    };
    check(1, &[apart; 10]);
}

#[test]
fn cut_selects_fresh_arrangement_without_changing_buffered_frames() {
    let before = frame([40., 96., 152.], [12., 20., 10.], Layout::SingleLeft);
    let large = Frame {
        widths: [12., 32., 10.],
        ..before
    };
    let after = frame([40., 96., 152.], [10., 20., 12.], Layout::SingleRight);
    check(
        1,
        &[
            vec![before; 2],
            vec![large; 4],
            vec![Frame { cut: true, ..after }],
            vec![after; 2],
        ]
        .concat(),
    );
}

#[test]
fn three_close_faces_stay_together_with_stacking_enabled() {
    let together = frame([71., 96., 121.], [12., 16., 10.], Layout::Together);
    check(1, &[together; 10]);
}
