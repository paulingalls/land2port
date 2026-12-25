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
