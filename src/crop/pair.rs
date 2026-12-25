use super::{
    CropArea, CropResult, calculate_bounding_box, calculate_crop_from_largest_head,
    center_x_of_bbox, half_stack_dims, make_single_crop_centered, vertical_y_for_heads,
};
use usls::Hbb;

/// Calculates crop area for two heads
pub fn calculate_two_heads_crop(
    use_stack_crop: bool,
    frame_width: f32,
    frame_height: f32,
    head1: &Hbb,
    head2: &Hbb,
) -> CropResult {
    // Calculate the bounding box of the two heads
    let bbox = calculate_bounding_box(&[head1, head2]);

    // Check if the width of the bounding box is less than or equal to 3/4 of the frame height
    if bbox.width <= frame_height * 0.75 {
        // Return a single crop centered on the bounding box
        CropResult::Single(centre_on_pair(&bbox, frame_width, frame_height))
    } else if use_stack_crop {
        // Return two crops with specific dimensions and positions
        let (crop_width, crop_height, default_y) = half_stack_dims(frame_width, frame_height);

        let (left_head, right_head) = if head1.cx() <= head2.cx() {
            (head1, head2)
        } else {
            (head2, head1)
        };

        // Determine vertical placement for each side
        let crop1_y = vertical_y_for_heads(&[left_head], default_y, frame_height, crop_height);
        let crop2_y = vertical_y_for_heads(&[right_head], default_y, frame_height, crop_height);

        // Calculate default x positions
        let mut crop1_x = 0.0;
        let mut crop2_x = crop_width;

        // Calculate how much of each head is in each crop with default positions
        let left_head_in_crop1 =
            (left_head.xmax().min(crop1_x + crop_width) - left_head.xmin().max(crop1_x)).max(0.0);
        let left_head_in_crop2 =
            (left_head.xmax().min(crop2_x + crop_width) - left_head.xmin().max(crop2_x)).max(0.0);
        let right_head_in_crop1 =
            (right_head.xmax().min(crop1_x + crop_width) - right_head.xmin().max(crop1_x)).max(0.0);
        let right_head_in_crop2 =
            (right_head.xmax().min(crop2_x + crop_width) - right_head.xmin().max(crop2_x)).max(0.0);

        // Check if either head spans both crops
        let left_head_spans = left_head_in_crop1 > 0.0 && left_head_in_crop2 > 0.0;
        let right_head_spans = right_head_in_crop1 > 0.0 && right_head_in_crop2 > 0.0;

        if left_head_spans || right_head_spans {
            // Default positions
            crop1_x = 0.0;
            crop2_x = crop_width;

            // Nudge crop1 right if needed to fully contain the left head
            if left_head.xmax() > crop1_x + crop_width {
                crop1_x = left_head.xmax() - crop_width;
            }
            if left_head.xmin() < crop1_x {
                crop1_x = left_head.xmin();
            }
            crop1_x = crop1_x.max(0.0).min(crop_width);

            // Nudge crop2 left if needed to fully contain the right head
            if right_head.xmin() < crop2_x {
                crop2_x = right_head.xmin();
            }
            if right_head.xmax() > crop2_x + crop_width {
                crop2_x = right_head.xmax() - crop_width;
            }
            crop2_x = crop2_x.max(0.0).min(crop_width);
        }

        // First crop
        let crop1 = CropArea::new(crop1_x, crop1_y, crop_width, crop_height);

        // Second crop
        let crop2 = CropArea::new(crop2_x, crop2_y, crop_width, crop_height);

        CropResult::Stacked(crop1, crop2)
    } else {
        calculate_crop_from_largest_head(frame_width, frame_height, &[head1, head2])
    }
}

pub(crate) fn centre_on_pair(bounds: &CropArea, width: f32, height: f32) -> CropArea {
    make_single_crop_centered(center_x_of_bbox(bounds), width, height)
}

pub(crate) fn separate_pair(
    left_pane: &CropArea,
    right_pane: &CropArea,
    faces: [&Hbb; 2],
    width: f32,
    height: f32,
) -> Option<CropResult> {
    // A detection can end just past the source, where no pane reaches.
    let faces = faces.map(|face| {
        Hbb::from_xyxy(
            face.xmin().max(0.),
            face.ymin().max(0.),
            face.xmax().min(width),
            face.ymax().min(height),
        )
    });
    if !faces
        .iter()
        .any(|face| mostly_shown(left_pane, face) && mostly_shown(right_pane, face))
    {
        return None;
    }
    let [left, right] = if faces[0].cx() <= faces[1].cx() {
        [&faces[0], &faces[1]]
    } else {
        [&faces[1], &faces[0]]
    };
    let gap = right.xmin() - left.xmax();
    if gap <= 0. {
        return None;
    }
    let inset = (gap * 0.05).min(width * 0.01);
    let full_width = left_pane.width;
    Some(CropResult::Stacked(
        separated_pane(left, full_width, 0., right.xmin() - inset, height)?,
        separated_pane(right, full_width, left.xmax() + inset, width, height)?,
    ))
}

fn mostly_shown(pane: &CropArea, face: &Hbb) -> bool {
    let horizontal = face.xmax().min(pane.x + pane.width) - face.xmin().max(pane.x);
    let vertical = face.ymax().min(pane.y + pane.height) - face.ymin().max(pane.y);
    vertical > 0. && horizontal > face.width() / 2.
}

fn separated_pane(
    face: &Hbb,
    full_width: f32,
    low: f32,
    high: f32,
    frame_height: f32,
) -> Option<CropArea> {
    let width = full_width.min(high - low);
    let height = width * (8. / 9.);
    if width < full_width * 0.6
        || height > frame_height
        || face.width() >= width * 0.7
        || face.height() >= height * 0.8
    {
        return None;
    }

    // Use the source pixel dimensions for containment because the renderer truncates.
    let pixel_width = width.floor();
    let pixel_height = height.floor();
    let min_x = low.max(face.xmax() - pixel_width).ceil();
    let max_x = (high - pixel_width).min(face.xmin()).floor();
    if min_x > max_x {
        return None;
    }
    let x = (face.cx() - pixel_width / 2.).round().clamp(min_x, max_x);
    let default_y = (frame_height - pixel_height) / 2.;
    let y = vertical_y_for_heads(&[face], default_y, frame_height, pixel_height)
        .ceil()
        .min(face.ymin().floor());
    Some(CropArea::new(x, y, width, height))
}
