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
    for group in [
        [&a, &b, &c, &d, &extra].as_slice(),
        &[&b, &c, &extra, &middle],
    ] {
        assert!(matches!(
            calculate_crop(true, false, 1920., 1080., group).unwrap(),
            CropResult::Single(_)
        ));
    }
}
