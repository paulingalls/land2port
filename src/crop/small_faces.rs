use usls::Hbb;

const SMALL_SECOND_AREA_RATIO: f32 = 4.;
const SMALL_THIRD_AREA_RATIO: f32 = 6.;

pub(crate) enum ReducedFaces<'a> {
    OneByArea([&'a Hbb; 1]),
    Two([&'a Hbb; 2]),
}

impl<'a> ReducedFaces<'a> {
    pub(crate) fn dropped_by_area(&self) -> bool {
        matches!(self, Self::OneByArea(_))
    }

    pub(crate) fn as_slice(&self) -> &[&'a Hbb] {
        match self {
            Self::OneByArea(faces) => faces,
            Self::Two(faces) => faces,
        }
    }
}

pub(crate) fn layout_faces<'a>(objects: &[&'a Hbb]) -> Option<ReducedFaces<'a>> {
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
    if large.area() >= SMALL_SECOND_AREA_RATIO * small.area() {
        Some(ReducedFaces::OneByArea([large]))
    } else {
        dropped_third.then_some(ReducedFaces::Two([a, b]))
    }
}
