use super::CropArea;
use usls::Hbb;

pub(super) fn repeat_faces(top: &CropArea, bottom: &CropArea, heads: &[&Hbb]) -> bool {
    let width = (top.x + top.width).min(bottom.x + bottom.width) - top.x.max(bottom.x);
    let height = (top.y + top.height).min(bottom.y + bottom.height) - top.y.max(bottom.y);
    let smaller_area = (top.width * top.height).min(bottom.width * bottom.height);

    width.max(0.) * height.max(0.) > smaller_area / 2.
        && heads
            .iter()
            .all(|head| contains_centre(top, head) == contains_centre(bottom, head))
}

fn contains_centre(pane: &CropArea, head: &Hbb) -> bool {
    (pane.x..=pane.x + pane.width).contains(&head.cx())
        && (pane.y..=pane.y + pane.height).contains(&head.cy())
}
