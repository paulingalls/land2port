use usls::Hbb;

const SMALL_THIRD_AREA_RATIO: f32 = 6.;

pub(crate) fn without_small_third<'a>(objects: &[&'a Hbb]) -> Option<[&'a Hbb; 2]> {
    let &[a, b, c] = objects else {
        return None;
    };
    let mut ranked = [a, b, c];
    ranked.sort_by(|a, b| b.area().total_cmp(&a.area()));
    let [first, second, third] = ranked;
    (second.area() >= SMALL_THIRD_AREA_RATIO * third.area()).then_some([first, second])
}
