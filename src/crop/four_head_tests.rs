use super::*;

#[test]
fn four_spread_faces_stack_in_horizontal_order_even_with_a_dominant_face() {
    let a = Hbb::from_xyxy(20., 10., 140., 130.);
    let b = Hbb::from_xyxy(650., 200., 740., 300.);
    let c = Hbb::from_xyxy(890., 800., 990., 940.);
    let d = Hbb::from_xyxy(1530., 840., 1720., 1070.);
    let heads = [&d, &b, &a, &c];
    let CropResult::Stacked(top, bottom) =
        calculate_crop(true, false, 1920., 1080., &heads).unwrap()
    else {
        panic!("expected a pair per row");
    };
    for (row, pair) in [(&top, [&a, &b]), (&bottom, [&c, &d])] {
        assert!((row.width / row.height - 9. / 8.).abs() < 0.001);
        assert!(row.x >= 0. && row.x + row.width <= 1920.);
        assert!(row.y >= 0. && row.y + row.height <= 1080.);
        for face in pair {
            assert!(row.x <= face.xmin() && row.x + row.width >= face.xmax());
            assert!(row.y <= face.ymin() && row.y + row.height >= face.ymax());
        }
    }
    assert!(top.x + top.width <= c.xmin() && bottom.x >= b.xmax());
    assert_eq!(
        calculate_crop(false, false, 1920., 1080., &heads).unwrap(),
        calculate_single_head_crop(1920., 1080., &d)
    );
    let extra = Hbb::from_xyxy(1250., 400., 1350., 500.);
    let middle = Hbb::from_xyxy(1050., 400., 1150., 500.);
    assert!(matches!(
        calculate_crop(true, false, 1920., 1080., &[&b, &c, &extra, &middle]).unwrap(),
        CropResult::Single(_)
    ));
}

#[test]
fn four_face_stack_ignores_only_extras_below_the_area_cutoff() {
    let people = [
        Hbb::from_xyxy(120., 450., 230., 570.),
        Hbb::from_xyxy(560., 430., 680., 590.),
        Hbb::from_xyxy(1010., 430., 1140., 590.),
        Hbb::from_xyxy(1520., 480., 1680., 650.),
    ];
    let [a, b, c, d] = &people;
    let small = Hbb::from_xyxy(1560., 240., 1640., 350.);
    let smaller = Hbb::from_xyxy(800., 200., 850., 260.);
    let peer = Hbb::from_xyxy(1560., 240., 1641., 350.);
    let crop = |stack, heads: &[&Hbb]| calculate_crop(stack, false, 1920., 1080., heads).unwrap();

    let four = crop(true, &[a, b, c, d]);
    assert!(matches!(four, CropResult::Stacked(..)));
    // The fourth face has exactly 1.5 times the area of the small face.
    assert_eq!(crop(true, &[&small, a, b, c, d]), four);
    assert_eq!(crop(true, &[d, &smaller, c, b, &small, a]), four);
    assert!(matches!(crop(true, &[a, b, c, d, &peer]), CropResult::Single(_)));

    let compact = [120., 270., 420., 570.]
        .map(|x| Hbb::from_xyxy(x, 450., x + 110., 570.));
    let [a, b, c, d] = &compact;
    assert_eq!(
        crop(false, &[a, b, c, d, &small]),
        CropResult::Single(CropArea::new(555., 0., 810., 1080.))
    );
}
