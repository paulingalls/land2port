use usls::Hbb;

const SMALL_SECOND_AREA_RATIO: f32 = 4.;
const SMALL_THIRD_AREA_RATIO: f32 = 6.;
const SIDE_MARGIN_RATIO: f32 = 0.002;

pub(crate) enum ReducedFaces<'a> {
    OneByArea([&'a Hbb; 1]),
    OneBySide([&'a Hbb; 1]),
    Two([&'a Hbb; 2]),
}

impl<'a> ReducedFaces<'a> {
    pub(crate) fn dropped_by_area(&self) -> bool {
        matches!(self, Self::OneByArea(_))
    }

    pub(crate) fn as_slice(&self) -> &[&'a Hbb] {
        match self {
            Self::OneByArea(faces) | Self::OneBySide(faces) => faces,
            Self::Two(faces) => faces,
        }
    }
}

pub(crate) fn layout_faces<'a>(
    objects: &[&'a Hbb],
    frame_width: u32,
) -> Option<ReducedFaces<'a>> {
    let ([a, b], dropped_third) = match *objects {
        [a, b, c] => {
            let mut ranked = [a, b, c];
            ranked.sort_by(|a, b| b.area().total_cmp(&a.area()));
            let [first, second, third] = ranked;
            if second.area() < SMALL_THIRD_AREA_RATIO * third.area() {
                return None;
            }
            ([first, second], true)
        }
        [a, b] => ([a, b], false),
        _ => return None,
    };
    let (large, small) = if a.area() >= b.area() { (a, b) } else { (b, a) };
    let frame_width = frame_width as f32;
    let margin = frame_width * SIDE_MARGIN_RATIO;
    let touches_side = small.xmin() <= margin || small.xmax() >= frame_width - margin;
    if touches_side && small.width() < small.height() / 3. {
        Some(ReducedFaces::OneBySide([large]))
    } else if large.area() >= SMALL_SECOND_AREA_RATIO * small.area() {
        Some(ReducedFaces::OneByArea([large]))
    } else {
        dropped_third.then_some(ReducedFaces::Two([a, b]))
    }
}
