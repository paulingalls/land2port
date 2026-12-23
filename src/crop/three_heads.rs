use super::{
    CropArea, CropResult, calculate_bounding_box, calculate_crop_from_largest_head,
    center_x_of_bbox, half_stack_dims, make_single_crop_centered, vertical_y_for_heads,
};
use usls::Hbb;

#[derive(Clone, Copy)]
enum Arrangement {
    SingleLeft,
    SingleRight,
    Halves,
}

#[derive(Default)]
pub(crate) struct ThreeHeads(Option<Arrangement>);

impl ThreeHeads {
    pub(super) fn calculate(
        &mut self,
        use_stack_crop: bool,
        frame_width: f32,
        frame_height: f32,
        heads: &[&Hbb],
    ) -> CropResult {
        let bbox = calculate_bounding_box(heads);
        if bbox.width <= frame_height * (3.0 / 4.0) {
            return CropResult::Single(make_single_crop_centered(
                center_x_of_bbox(&bbox),
                frame_width,
                frame_height,
            ));
        }
        if !use_stack_crop {
            return calculate_crop_from_largest_head(frame_width, frame_height, heads);
        }

        let mut sorted = [heads[0], heads[1], heads[2]];
        sorted.sort_by(|a, b| a.cx().total_cmp(&b.cx()));
        let [left, middle, right] = sorted;

        let bounds = (frame_width, frame_height);
        let left_stack = Candidate::new(
            asymmetric(&[left], &[middle, right], frame_width, frame_height),
            &sorted,
            bounds,
            Some(1),
        );
        let right_stack = Candidate::new(
            asymmetric(&[left, middle], &[right], frame_width, frame_height),
            &sorted,
            bounds,
            Some(2),
        );
        let halves = Candidate::new(
            halves(frame_width, frame_height, heads),
            &sorted,
            bounds,
            None,
        );

        let left = (Arrangement::SingleLeft, left_stack);
        let right = (Arrangement::SingleRight, right_stack);
        let halves = (Arrangement::Halves, halves);
        let [preferred, alternate] = if area(sorted[0]) > area(sorted[2]) {
            [&left, &right]
        } else {
            [&right, &left]
        };
        let separating = [preferred, alternate]
            .into_iter()
            .find(|(_, candidate)| candidate.separates());
        let containing = [preferred, alternate]
            .into_iter()
            .find(|(_, candidate)| candidate.contains);
        let chosen = match self.0 {
            None if halves.1.repeats && separating.is_some() => separating.unwrap_or(&halves),
            None if similar_sizes_and_spacing(sorted) => containing.unwrap_or(&halves),
            None => &halves,
            Some(Arrangement::Halves) if halves.1.repeats && separating.is_some() => {
                separating.unwrap_or(&halves)
            }
            Some(Arrangement::Halves) if !halves.1.contains => containing.unwrap_or(&halves),
            Some(Arrangement::Halves) => &halves,
            Some(arrangement) => {
                let (held, other) = match arrangement {
                    Arrangement::SingleLeft => (&left, &right),
                    Arrangement::SingleRight => (&right, &left),
                    Arrangement::Halves => unreachable!(),
                };
                if held.1.contains {
                    if held.1.repeats && other.1.separates() {
                        other
                    } else {
                        held
                    }
                } else if other.1.contains {
                    other
                } else {
                    &halves
                }
            }
        };
        self.0 = Some(chosen.0);
        let [top, bottom] = chosen.1.panes.clone();
        CropResult::Stacked(top, bottom)
    }
}

struct Candidate {
    panes: [CropArea; 2],
    contains: bool,
    repeats: bool,
}

impl Candidate {
    fn new(
        panes: [CropArea; 2],
        heads: &[&Hbb; 3],
        bounds: (f32, f32),
        split: Option<usize>,
    ) -> Self {
        let (width, height) = bounds;
        let mut contains = true;
        let mut repeats = false;
        for (i, head) in heads.iter().enumerate() {
            let [top, bottom] = panes.each_ref().map(|pane| {
                head.xmin().clamp(0., width) >= pane.x
                    && head.xmax().clamp(0., width) <= pane.x + pane.width
                    && head.ymin().clamp(0., height) >= pane.y
                    && head.ymax().clamp(0., height) <= pane.y + pane.height
            });
            contains &= match split {
                Some(split) if i < split => top,
                Some(_) => bottom,
                None => top || bottom,
            };
            repeats |= top && bottom;
        }
        Self {
            panes,
            contains,
            repeats,
        }
    }

    fn separates(&self) -> bool {
        self.contains && !self.repeats
    }
}

fn similar_sizes_and_spacing([left, middle, right]: [&Hbb; 3]) -> bool {
    let areas = [left, middle, right].map(area);
    let min_area = areas.iter().fold(f32::MAX, |a, &b| a.min(b));
    let max_area = areas.iter().fold(f32::MIN, |a, &b| a.max(b));
    let spacing1 = middle.cx() - left.cx();
    let spacing2 = right.cx() - middle.cx();
    max_area / min_area <= 2.5 && spacing1.max(spacing2) / spacing1.min(spacing2) <= 2.0
}

fn area(head: &Hbb) -> f32 {
    head.width() * head.height()
}

fn asymmetric(top: &[&Hbb], bottom: &[&Hbb], width: f32, height: f32) -> [CropArea; 2] {
    let pane_height = height * 0.8;
    let pane = |group: &[&Hbb]| {
        let (aspect, center) = match group {
            [head] => (0.9, head.cx()),
            [left, right] => (
                1.5,
                (left.xmin().min(right.xmin()) + left.xmax().max(right.xmax())) / 2.0,
            ),
            _ => unreachable!(),
        };
        let pane_width = pane_height * aspect;
        let x = (center - pane_width / 2.0).max(0.0).min(width - pane_width);
        let y = vertical_y_for_heads(group, height * 0.1, height, pane_height);
        CropArea::new(x, y, pane_width, pane_height)
    };
    [pane(top), pane(bottom)]
}

fn halves(frame_width: f32, frame_height: f32, heads: &[&Hbb]) -> [CropArea; 2] {
    // Mirror the two-heads stacked crop: two half-width crops side-by-side with 8:9 height
    let (crop_width, crop_height, default_y) = half_stack_dims(frame_width, frame_height);

    // Default crop positions
    let mut x1 = 0.0;
    let mut x2 = crop_width;
    let mut crop1_y = default_y;
    let mut crop2_y = default_y;
    let crop1_default = CropArea::new(x1, crop1_y, crop_width, crop_height);
    let crop2_default = CropArea::new(x2, crop2_y, crop_width, crop_height);

    // Check if all heads are fully contained in at least one default crop
    let all_heads_contained = heads.iter().all(|head| {
        let head_xmin = head.xmin();
        let head_xmax = head.xmax();
        let in_crop1 =
            head_xmin >= crop1_default.x && head_xmax <= crop1_default.x + crop1_default.width;
        let in_crop2 =
            head_xmin >= crop2_default.x && head_xmax <= crop2_default.x + crop2_default.width;
        in_crop1 || in_crop2
    });

    if all_heads_contained {
        // Vertically adjust crops while keeping default x positions
        let frame_center = frame_width / 2.0;
        let mut left_heads = Vec::new();
        let mut right_heads = Vec::new();
        for head in heads {
            if head.cx() < frame_center {
                left_heads.push(*head);
            } else {
                right_heads.push(*head);
            }
        }

        let left_y = vertical_y_for_heads(&left_heads, default_y, frame_height, crop_height);

        let right_y = vertical_y_for_heads(&right_heads, default_y, frame_height, crop_height);

        let crop1 = CropArea::new(0.0, left_y, crop_width, crop_height);
        let crop2 = CropArea::new(crop_width, right_y, crop_width, crop_height);
        return [crop1, crop2];
    }

    // Assign heads to crops based on which side of the frame they're closer to
    let frame_center = frame_width / 2.0;
    let mut crop1_heads = Vec::new();
    let mut crop2_heads = Vec::new();
    for head in heads {
        if head.cx() < frame_center {
            crop1_heads.push(*head);
        } else {
            crop2_heads.push(*head);
        }
    }

    // Vertical positioning per side (top/bottom bias like two-heads)
    if !crop1_heads.is_empty() {
        crop1_y = vertical_y_for_heads(&crop1_heads, default_y, frame_height, crop_height);
    }

    if !crop2_heads.is_empty() {
        crop2_y = vertical_y_for_heads(&crop2_heads, default_y, frame_height, crop_height);
    }

    // Horizontal positioning to contain assigned heads
    if !crop1_heads.is_empty() {
        let min_x = crop1_heads
            .iter()
            .map(|h| h.xmin())
            .fold(f32::MAX, f32::min);
        let max_x = crop1_heads
            .iter()
            .map(|h| h.xmax())
            .fold(f32::MIN, f32::max);
        if max_x - min_x > crop_width {
            x1 = (min_x + max_x - crop_width) / 2.0;
        } else {
            x1 = min_x;
        }
        // Clamp within its half
        x1 = x1.max(0.0).min(crop_width);
    }

    if !crop2_heads.is_empty() {
        let min_x = crop2_heads
            .iter()
            .map(|h| h.xmin())
            .fold(f32::MAX, f32::min);
        let max_x = crop2_heads
            .iter()
            .map(|h| h.xmax())
            .fold(f32::MIN, f32::max);
        if max_x - min_x > crop_width {
            x2 = (min_x + max_x - crop_width) / 2.0;
        } else {
            x2 = max_x - crop_width;
        }
        // Clamp within its half start position
        x2 = x2.max(0.0).min(crop_width);
    }

    // Create the crops
    let mut crop1 = CropArea::new(x1, crop1_y, crop_width, crop_height);
    let mut crop2 = CropArea::new(x2, crop2_y, crop_width, crop_height);

    // Verify that every head is fully contained in at least one crop, adjust if not
    for head in heads {
        let head_xmin = head.xmin();
        let head_xmax = head.xmax();
        let head_center = head.cx();
        let in_crop1 = head_xmin >= crop1.x && head_xmax <= crop1.x + crop1.width;
        let in_crop2 = head_xmin >= crop2.x && head_xmax <= crop2.x + crop2.width;
        if !in_crop1 && !in_crop2 {
            let dist_to_crop1 = (head_center - (crop1.x + crop1.width / 2.0)).abs();
            let dist_to_crop2 = (head_center - (crop2.x + crop2.width / 2.0)).abs();
            if dist_to_crop1 <= dist_to_crop2 {
                let new_x1 = head_xmin;
                x1 = new_x1.max(0.0).min(crop_width);
                crop1 = CropArea::new(x1, crop1_y, crop_width, crop_height);
            } else {
                let new_x2 = head_xmax - crop_width;
                x2 = new_x2.max(0.0).min(crop_width);
                crop2 = CropArea::new(x2, crop2_y, crop_width, crop_height);
            }
        }
    }
    [crop1, crop2]
}
