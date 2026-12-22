use super::*;

fn crop(stack: bool, width: f32, height: f32, boxes: &[(f32, f32, f32, f32)]) -> CropResult {
    let heads: Vec<_> = boxes
        .iter()
        .map(|&(x, y, w, h)| Hbb::from_xywh(x, y, w, h))
        .collect();
    let heads: Vec<_> = heads.iter().collect();
    calculate_crop(stack, false, width, height, &heads).unwrap()
}

fn wide_stack(top: (f32, f32), bottom: (f32, f32)) -> CropResult {
    let height = 960. * (8. / 9.);
    CropResult::Stacked(
        CropArea::new(top.0, top.1 - height / 2., 960., height),
        CropArea::new(bottom.0, bottom.1 - height / 2., 960., height),
    )
}

#[test]
fn two_faces_in_both_panes_require_strictly_more_than_half_overlap() {
    // Panes at y = 0 keep their heights free of rounding, so 480 shares exactly half.
    let height = 960. * (8. / 9.);
    for left in [479., 480., 481.] {
        let boxes = [(left, 0., 1000., 100.), (1000., 0., 840., 100.)];
        let largest = CropResult::Single(CropArea::new(left + 95., 0., 810., 1080.));
        assert_eq!(crop(false, 1920., 1080., &boxes), largest);
        let expected = if left == 481. {
            largest
        } else {
            wide_stack((left, height / 2.), (960., height / 2.))
        };
        assert_eq!(
            crop(true, 1920., 1080., &boxes),
            expected,
            "left pane at {left}"
        );
    }
}

#[test]
fn mostly_shared_panes_keep_faces_unique_to_either_pane() {
    let boxes = [
        (420., 400., 142., 100.),
        (666., 400., 400., 100.),
        (1467., 400., 272., 100.),
    ];
    assert_eq!(
        crop(true, 1920., 1080., &boxes),
        wide_stack((420., 450.), (779., 450.)),
    );
    assert_eq!(
        crop(false, 1920., 1080., &boxes),
        CropResult::Single(CropArea::new(461., 0., 810., 1080.)),
    );
}

#[test]
fn vertically_offset_panes_use_shared_area_and_face_height() {
    let boxes = |left, top_y, bottom_y| [(left, top_y, 1000., 100.), (1000., bottom_y, 840., 100.)];
    // Both faces are shared, but the vertical offset puts the shared area below half.
    assert_eq!(
        crop(true, 1920., 1080., &boxes(500., 400., 500.)),
        wide_stack((500., 450.), (960., 550.)),
    );
    // More than half is shared, but the upper face is above the lower pane.
    let CropResult::Stacked(top, bottom) = crop(true, 1920., 1080., &boxes(540., 0., 450.)) else {
        panic!("expected a pane for the upper face");
    };
    assert_eq!(top, CropArea::new(540., 0., 960., 960. * (8. / 9.)));
    assert_eq!(
        bottom,
        CropArea::new(960., 500. - top.height / 2., 960., top.height)
    );
    // The same overlap, with the upper face missing from the first pane instead.
    let CropResult::Stacked(top, bottom) = crop(true, 1920., 1080., &boxes(540., 450., 0.)) else {
        panic!("expected a pane for the upper face");
    };
    assert_eq!(
        top,
        CropArea::new(540., 500. - bottom.height / 2., 960., bottom.height)
    );
    assert_eq!(bottom, CropArea::new(960., 0., 960., 960. * (8. / 9.)));
}

#[test]
fn unequal_panes_compare_overlap_to_the_smaller_area_in_either_order() {
    let right = [
        (109., 27., 22., 22.),
        (143., 27., 22., 22.),
        (172., 52., 24., 24.),
    ];
    let left = right.map(|(x, y, w, h)| (192. - x - w, y, w, h));
    let expected = [111., 0.].map(|x| CropResult::Single(CropArea::new(x, 0., 81., 108.)));
    let crops = |stack| [right, left].map(|boxes| crop(stack, 192., 108., &boxes));
    assert_eq!(crops(false), expected);
    assert_eq!(crops(true), expected);
}

#[test]
fn separated_groups_keep_their_pane_positions() {
    let two = [(100., 400., 100., 100.), (1500., 400., 200., 100.)];
    let three = [
        (0., 400., 100., 100.),
        (900., 400., 200., 100.),
        (1550., 400., 50., 100.),
    ];
    let special = [350., 910., 1470.].map(|x| (x, 400., 100., 100.));
    let special_stack = CropResult::Stacked(
        CropArea::new(32., 18., 1296., 864.),
        CropArea::new(1131.2, 18., 777.6, 864.),
    );
    for (boxes, expected, single_x) in [
        (&two[..], wide_stack((0., 450.), (960., 450.)), 1110.),
        (&three[..], wide_stack((0., 450.), (640., 450.)), 595.),
        (&special[..], special_stack, 1110.),
    ] {
        assert_eq!(crop(true, 1920., 1080., boxes), expected);
        assert_eq!(
            crop(false, 1920., 1080., boxes),
            CropResult::Single(CropArea::new(single_x, 0., 810., 1080.)),
        );
    }
}

#[test]
fn four_faces_keep_their_distinct_panes_even_with_more_than_half_shared() {
    let boxes = [
        (1030., 670., 50., 50.),
        (1300., 80., 60., 60.),
        (1730., 130., 50., 50.),
        (1820., 120., 50., 50.),
    ];
    assert_eq!(
        crop(true, 1920., 1080., &boxes),
        CropResult::Stacked(
            CropArea::new(715., 0., 960., 960. * (8. / 9.)),
            CropArea::new(1360., 0., 560., 560. * (8. / 9.)),
        ),
    );
    assert_eq!(
        crop(false, 1920., 1080., &boxes),
        CropResult::Single(CropArea::new(555., 0., 810., 1080.)),
    );
}
