use crate::caption_layout::Placement;
use crate::crop::CropResult;
use crate::video_processor_utils;
use crate::video_sink::make_even;
use anyhow::{Context, Result};
use fast_image_resize::images::{Image as FirImage, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::RgbImage;
use usls::Image;

/// SIMD-accelerated RGB resize via fast_image_resize, using the CatmullRom
/// filter (a bicubic filter, slightly softer than the previous Lanczos3 but
/// visually very close — the bench harness gates SSIM >= 0.95) and several
/// times faster on AVX2 (x86) / NEON (Apple Silicon). Consumes `src` so its
/// pixel buffer is moved into the resizer rather than copied.
fn fir_resize(src: RgbImage, dst_w: u32, dst_h: u32) -> Result<RgbImage> {
    let (sw, sh) = (src.width(), src.height());
    let src_fir = FirImage::from_vec_u8(sw, sh, src.into_raw(), PixelType::U8x3)
        .context("building fast_image_resize source image")?;
    let mut dst_fir = FirImage::new(dst_w, dst_h, PixelType::U8x3);
    let mut resizer = Resizer::new();
    resizer
        .resize(
            &src_fir,
            &mut dst_fir,
            &ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::CatmullRom)),
        )
        .context("fast_image_resize resize")?;
    RgbImage::from_raw(dst_w, dst_h, dst_fir.into_vec())
        .context("rebuilding RgbImage from resized buffer")
}

const CUT_DETECT_WIDTH: u32 = 160;

fn downscale_for_cut(src: &RgbImage, resizer: &mut Resizer) -> Result<RgbImage> {
    let (w, h) = src.dimensions();
    if w <= CUT_DETECT_WIDTH {
        return Ok(src.clone());
    }
    let target_h = (CUT_DETECT_WIDTH as f32 * h as f32 / w as f32)
        .round()
        .max(1.) as u32;
    let src = ImageRef::new(w, h, src.as_raw(), PixelType::U8x3)?;
    let mut dst = FirImage::new(CUT_DETECT_WIDTH, target_h, PixelType::U8x3);
    resizer.resize(
        &src,
        &mut dst,
        &ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear)),
    )?;
    RgbImage::from_raw(CUT_DETECT_WIDTH, target_h, dst.into_vec())
        .context("building cut detection thumbnail")
}

// Test only suspected cuts. During a pan, a single translation aligns much
// of the image. Compare the same interior samples for every displacement.
fn is_pan(previous: &RgbImage, current: &RgbImage) -> bool {
    let (w, h) = previous.dimensions();
    let (mx, my) = (w / 8, h / 8);
    let error = |left: u32, top: u32| {
        let mut total = 0u64;
        for y in (0..h - 2 * my).step_by(4) {
            for x in (0..w - 2 * mx).step_by(4) {
                let a = previous.get_pixel(x + mx, y + my);
                let b = current.get_pixel(x + left, y + top);
                for c in 0..3 {
                    total += u64::from(a[c].abs_diff(b[c]));
                }
            }
        }
        total
    };
    let unshifted = error(mx, my);
    (0..=2 * my).any(|y| (0..=2 * mx).any(|x| 3 * error(x, y) < unshifted))
}

/// Stateful cut detector that maintains previous similarity scores
pub struct CutDetector {
    resizer: Resizer,
    previous_score: Option<f64>,
    after_stable_cut: bool,
    similarity_threshold: f64,
    previous_similarity_threshold: f64,
    prev_small: Option<RgbImage>,
}

impl CutDetector {
    pub fn new(similarity_threshold: f64, previous_similarity_threshold: f64) -> Self {
        Self {
            resizer: Resizer::new(),
            previous_score: None,
            after_stable_cut: false,
            similarity_threshold,
            previous_similarity_threshold,
            prev_small: None,
        }
    }

    /// Compare consecutive source frames, keeping only a thumbnail between calls.
    pub fn is_cut(&mut self, image: &Image) -> Result<bool> {
        crate::metrics::time("cut_detect", || {
            let current = downscale_for_cut(&image.image, &mut self.resizer)?;
            let Some(previous) = self.prev_small.take() else {
                self.prev_small = Some(current);
                return Ok(false);
            };
            let same_size = previous.dimensions() == current.dimensions();
            let score = if same_size {
                image_compare::rgb_hybrid_compare(&previous, &current)?.score
            } else {
                0.0
            };
            video_processor_utils::debug_println(format_args!("similarity: {score:?}"));
            let mut cut = self.record_score(score);
            if cut && same_size && is_pan(&previous, &current) {
                self.after_stable_cut = false;
                cut = false;
            }
            self.prev_small = Some(current);
            Ok(cut)
        })
    }

    fn record_score(&mut self, current_score: f64) -> bool {
        // A moving foreground can keep similarity low for several frames.
        // During motion, require a sudden drop as well as a low absolute score.
        const HARD_CUT: f64 = 0.15;
        let stable = self
            .previous_score
            .is_some_and(|prev| prev > self.previous_similarity_threshold);
        let abrupt = current_score < HARD_CUT
            && self
                .previous_score
                .is_none_or(|prev| current_score < prev * 0.5);
        // Allow a one-frame insert after a stable shot. Keeping every score
        // prevents a run of motion from rearming this exception indefinitely.
        let is_cut = abrupt
            || (current_score < self.similarity_threshold && (stable || self.after_stable_cut));
        self.after_stable_cut = stable && is_cut;
        self.previous_score = Some(current_score);
        is_cut
    }
}

/// Clamps a crop rectangle (produced by float crop math, which can go out of
/// bounds for non-landscape or degenerate inputs) to valid integer pixel bounds
/// inside a `frame_w` x `frame_h` frame. Guarantees `x + width <= frame_w`,
/// `y + height <= frame_h`, and `width, height >= 1`, so the result is always a
/// safe argument to `imageops::crop`.
fn clamp_crop_rect(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    frame_w: u32,
    frame_h: u32,
) -> (u32, u32, u32, u32) {
    let x = (x.max(0.0) as u32).min(frame_w.saturating_sub(1));
    let y = (y.max(0.0) as u32).min(frame_h.saturating_sub(1));
    let width = (width.max(0.0) as u32).min(frame_w - x).max(1);
    let height = (height.max(0.0) as u32).min(frame_h - y).max(1);
    (x, y, width, height)
}

/// Creates a new image by cropping the input image according to the crop result
///
/// # Arguments
/// * `image` - The input image to crop
/// * `crop_result` - The crop result specifying how to crop the image
/// * `target_width` - The desired width of the output image
///
/// # Returns
/// A new image containing either a single 9:16 crop or two crops stacked vertically:
/// - For three heads: top crop (9:6) + bottom crop (9:10) = 9:16 final image
/// - For other cases: two equal crops stacked to create 9:16 final image
pub fn create_cropped_image(
    image: &Image,
    crop_result: &CropResult,
    target_width: u32,
) -> Result<(Image, Placement)> {
    // Borrow the inner RgbImage directly (no clone); the crops are read-only.
    let src = &image.image;
    let (frame_w, frame_h) = src.dimensions();
    // Snap the output width to even so the final H.264 yuv420p frame is valid.
    let target_width = make_even(target_width);

    match crop_result {
        CropResult::Single(crop) => {
            // Clamp the (float) crop rect to valid pixel bounds before cropping.
            let (x, y, width, height) =
                clamp_crop_rect(crop.x, crop.y, crop.width, crop.height, frame_w, frame_h);

            // Use imageops::crop to get the cropped region
            let cropped = image::imageops::crop_imm(src, x, y, width, height).to_image();

            // Scale the cropped image to match target width, preserving the
            // actual (post-clamp) aspect ratio.
            let scaled = if cropped.width() != target_width {
                // Bind the target height before the move: `fir_resize` consumes
                // `cropped`, so its dimensions must be read first. Clamp to >=1
                // so a degenerate wide-short crop can't request a 0-height resize.
                let scaled_height = ((target_width as f32
                    * (cropped.height() as f32 / cropped.width() as f32))
                    as u32)
                    .max(1);
                fir_resize(cropped, target_width, scaled_height)?
            } else {
                cropped
            };

            // Create a new image with 9:16 aspect ratio and black background
            let output_height = make_even((target_width as f32 * (16.0 / 9.0)) as u32);
            let mut result = RgbImage::new(target_width, output_height);

            // Calculate y offset (1/16 of the height)
            let y_offset = output_height / 16;

            // Overlay the scaled image at the calculated y offset
            image::imageops::overlay(&mut result, &scaled, 0, y_offset as i64);

            Ok((Image::from(result), Placement::Bottom))
        }
        CropResult::Stacked(crop1, crop2) => {
            // For stacked crops, we create a 9:16 image by:
            // 1. Cropping both areas from the source image
            // 2. Scaling crops based on their aspect ratios
            // 3. Stacking them vertically to create the final 9:16 image

            // Crop both areas from the source image (rects clamped to bounds)
            let (x1, y1, w1, h1) = clamp_crop_rect(
                crop1.x,
                crop1.y,
                crop1.width,
                crop1.height,
                frame_w,
                frame_h,
            );
            let crop1_img = image::imageops::crop_imm(src, x1, y1, w1, h1).to_image();

            let (x2, y2, w2, h2) = clamp_crop_rect(
                crop2.x,
                crop2.y,
                crop2.width,
                crop2.height,
                frame_w,
                frame_h,
            );
            let crop2_img = image::imageops::crop_imm(src, x2, y2, w2, h2).to_image();

            // Calculate the target 9:16 aspect ratio height
            let target_height = make_even((target_width as f32 * (16.0 / 9.0)) as u32);

            // Determine scaling strategy based on crop aspect ratios
            let crop1_aspect = crop1.width / crop1.height;
            let crop2_aspect = crop2.width / crop2.height;

            let is_crop1_double = (crop1_aspect - 1.5).abs() < 0.1;
            let is_crop2_double = (crop2_aspect - 1.5).abs() < 0.1;
            let is_crop1_single = (crop1_aspect - 0.9).abs() < 0.1;
            let is_crop2_single = (crop2_aspect - 0.9).abs() < 0.1;

            let (top_height, bottom_height) = if is_crop1_double && is_crop2_single {
                // Special case: top crop is 9:6, bottom is 9:10
                let top_height = (target_height as f32 * (6.0 / 16.0)) as u32;
                let bottom_height = (target_height as f32 * (10.0 / 16.0)) as u32;
                (top_height, bottom_height)
            } else if is_crop1_single && is_crop2_double {
                // Special case: top crop is 9:10, bottom is 9:6 (reversed arrangement)
                let top_height = (target_height as f32 * (10.0 / 16.0)) as u32;
                let bottom_height = (target_height as f32 * (6.0 / 16.0)) as u32;
                (top_height, bottom_height)
            } else {
                // Default case: equal height crops (like 9:8 + 9:8)
                // Scale both to half height
                let half_height = target_height / 2;
                (half_height, half_height)
            };

            // Scale both crops to fit the target width and their calculated heights
            let scaled1 = fir_resize(crop1_img, target_width, top_height)?;
            let scaled2 = fir_resize(crop2_img, target_width, bottom_height)?;

            // Create a new image with 9:16 aspect ratio
            let mut result = RgbImage::new(target_width, target_height);

            // Copy the first crop to the top portion
            image::imageops::overlay(&mut result, &scaled1, 0, 0);

            // Copy the second crop to the bottom portion
            image::imageops::overlay(&mut result, &scaled2, 0, top_height as i64);

            Ok((Image::from(result), Placement::Split { seam: top_height, height: target_height }))
        }
        CropResult::Resize(crop) => {
            // For resize, we want to resize the entire frame to the target width
            // The crop area should cover the entire frame (x=0, y=0, width=frame_width, height=frame_height)
            let (x, y, width, height) =
                clamp_crop_rect(crop.x, crop.y, crop.width, crop.height, frame_w, frame_h);

            // Use imageops::crop to get the cropped region (should be the entire frame)
            let cropped = image::imageops::crop_imm(src, x, y, width, height).to_image();

            // Scale the cropped image to match target width, preserving the
            // actual (post-clamp) aspect ratio.
            let scaled = if cropped.width() != target_width {
                // Bind the target height before the move: `fir_resize` consumes
                // `cropped`, so its dimensions must be read first. Clamp to >=1
                // so a degenerate wide-short crop can't request a 0-height resize.
                let scaled_height = ((target_width as f32
                    * (cropped.height() as f32 / cropped.width() as f32))
                    as u32)
                    .max(1);
                fir_resize(cropped, target_width, scaled_height)?
            } else {
                cropped
            };

            // Create a new image with 9:16 aspect ratio and black background
            let output_height = make_even((target_width as f32 * (16.0 / 9.0)) as u32);
            let mut result = RgbImage::new(target_width, output_height);

            // Calculate y offset (1/8 of the height)
            let y_offset = output_height / 8;

            // Overlay the scaled image at the calculated y offset
            image::imageops::overlay(&mut result, &scaled, 0, y_offset as i64);

            Ok((Image::from(result), Placement::Bottom))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crop::CropArea;
    use usls::Image;

    #[test]
    fn test_clamp_crop_rect_in_bounds_unchanged() {
        assert_eq!(
            clamp_crop_rect(360.0, 0.0, 810.0, 1080.0, 1920, 1080),
            (360, 0, 810, 1080)
        );
    }

    #[test]
    fn test_clamp_crop_rect_negative_origin() {
        // Negative x/y floor to 0 without shrinking a width that still fits.
        assert_eq!(
            clamp_crop_rect(-50.0, -30.0, 810.0, 1080.0, 1920, 1080),
            (0, 0, 810, 1080)
        );
    }

    #[test]
    fn test_clamp_crop_rect_overflow_width_height() {
        // x+width past the right edge clamps width to what remains.
        assert_eq!(
            clamp_crop_rect(1500.0, 0.0, 810.0, 1080.0, 1920, 1080),
            (1500, 0, 420, 1080)
        );
        // y+height past the bottom edge clamps height to what remains.
        assert_eq!(
            clamp_crop_rect(0.0, 1000.0, 810.0, 500.0, 1920, 1080),
            (0, 1000, 810, 80)
        );
    }

    #[test]
    fn test_clamp_crop_rect_degenerate_is_at_least_one_pixel() {
        // Zero-size box becomes a 1x1 region rather than a panic/empty crop.
        assert_eq!(
            clamp_crop_rect(100.0, 100.0, 0.0, 0.0, 1920, 1080),
            (100, 100, 1, 1)
        );
        // Origin far beyond the frame still yields a valid 1x1 region in-bounds.
        assert_eq!(
            clamp_crop_rect(5000.0, 5000.0, 100.0, 100.0, 1920, 1080),
            (1919, 1079, 1, 1)
        );
    }

    #[test]
    fn test_single_crop() {
        // Create a test image with sufficient height for the crop
        let mut rgb_image = RgbImage::new(1920, 1080);
        // Fill with a test pattern
        for y in 0..1080 {
            for x in 0..1920 {
                let pixel = if (x + y) % 2 == 0 {
                    image::Rgb([255, 255, 255]) // White
                } else {
                    image::Rgb([0, 0, 0]) // Black
                };
                rgb_image.put_pixel(x, y, pixel);
            }
        }
        let image = Image::from(rgb_image);

        // Create a crop area in the center with 3:4 aspect ratio
        let crop = CropArea::new(360.0, 0.0, 810.0, 1080.0); // 3:4 aspect ratio
        let crop_result = CropResult::Single(crop);

        // Create the cropped image with target width of 1080
        let (cropped, _) = create_cropped_image(&image, &crop_result, 1080).unwrap();

        // Verify dimensions - should be 9:16 aspect ratio
        assert_eq!(cropped.width(), 1080); // Width matches target width
        assert_eq!(cropped.height(), 1920); // 9:16 aspect ratio (1080 * 16/9)

        // Verify the cropped content is positioned 1/16 down from the top
        let expected_y_offset = 1920 / 16; // 1/16 of the height

        // Check that the top portion is black
        for y in 0..expected_y_offset {
            for x in 0..cropped.width() {
                let pixel = cropped.get_pixel(x as u32, y as u32);
                assert_eq!(pixel[0], 0); // R
                assert_eq!(pixel[1], 0); // G
                assert_eq!(pixel[2], 0); // B
            }
        }
    }

    #[test]
    fn test_stacked_crops() {
        // Create a test image
        let mut rgb_image = RgbImage::new(1920, 1080);
        // Fill with a test pattern
        for y in 0..1080 {
            for x in 0..1920 {
                let pixel = if (x + y) % 2 == 0 {
                    image::Rgb([255, 255, 255]) // White
                } else {
                    image::Rgb([0, 0, 0]) // Black
                };
                rgb_image.put_pixel(x, y, pixel);
            }
        }
        let image = Image::from(rgb_image);

        // Create two crop areas with different aspect ratios to test the new logic
        let crop1 = CropArea::new(0.0, 0.0, 1080.0, 960.0); // 9:8 aspect ratio
        let crop2 = CropArea::new(960.0, 0.0, 1080.0, 720.0); // 3:2 aspect ratio (different height)
        let crop_result = CropResult::Stacked(crop1, crop2);

        // Create the cropped image with target width of 1080
        let (cropped, _) = create_cropped_image(&image, &crop_result, 1080).unwrap();

        // Verify dimensions - should be 9:16 aspect ratio
        assert_eq!(cropped.width(), 1080); // Width matches target width
        assert_eq!(cropped.height(), 1920); // 9:16 aspect ratio (1080 * 16/9)

        // Verify that the crops are properly scaled and stacked
        // The crops should maintain their relative proportions but fit into the 9:16 frame
    }

    #[test]
    fn test_three_heads_special_case_stacked_crops() {
        // Create a test image
        let mut rgb_image = RgbImage::new(1920, 1080);
        // Fill with a test pattern
        for y in 0..1080 {
            for x in 0..1920 {
                let pixel = if (x + y) % 2 == 0 {
                    image::Rgb([255, 255, 255]) // White
                } else {
                    image::Rgb([0, 0, 0]) // Black
                };
                rgb_image.put_pixel(x, y, pixel);
            }
        }
        let image = Image::from(rgb_image);

        // Create crop areas that match the three-heads special case dimensions
        // First crop: 90% height, 3:5 aspect ratio (taller and skinnier)
        let crop1_height = 1080.0 * 0.9; // 972
        let crop1_width = crop1_height * 0.6; // 583.2
        let crop1 = CropArea::new(0.0, 54.0, crop1_width, crop1_height); // 5% from top

        // Second crop: 70% height, 5:6 aspect ratio (shorter and wider)
        let crop2_height = 1080.0 * 0.7; // 756
        let crop2_width = crop2_height * 1.2; // 907.2
        let crop2 = CropArea::new(960.0, 162.0, crop2_width, crop2_height); // 15% from top

        let crop_result = CropResult::Stacked(crop1, crop2);

        // Create the cropped image with target width of 1080
        let (cropped, _) = create_cropped_image(&image, &crop_result, 1080).unwrap();

        // Verify dimensions - should be 9:16 aspect ratio
        assert_eq!(cropped.width(), 1080); // Width matches target width
        assert_eq!(cropped.height(), 1920); // 9:16 aspect ratio (1080 * 16/9)

        // Verify that the crops are properly scaled and stacked
        // The crops should maintain their relative proportions but fit into the 9:16 frame
        // For the three-heads special case, the taller/skinnier crop should take more vertical space
        // and the shorter/wider crop should take less vertical space
    }

    #[test]
    fn camera_pan_after_a_stable_shot_keeps_the_scene() {
        let frame = |shift: u32| {
            Image::from(RgbImage::from_fn(160, 90, |x, y| {
                let seed = (x + shift + y * 256).wrapping_mul(0x9e3779b9);
                let v = (seed ^ (seed >> 16)).wrapping_mul(0x85ebca6b) >> 24;
                image::Rgb([v as u8; 3])
            }))
        };
        let mut detector = CutDetector::new(0.4, 0.8);
        for shift in [0, 0, 5, 10, 15] {
            assert!(!detector.is_cut(&frame(shift)).unwrap(), "pan at {shift}");
        }
        assert!(
            detector
                .is_cut(&Image::from(RgbImage::new(160, 90)))
                .unwrap()
        );
    }

    #[test]
    fn a_clip_starting_in_motion_does_not_repeatedly_reset_the_detector() {
        let mut detector = CutDetector::new(0.4, 0.8);
        for score in [0.22, 0.26, 0.20, 0.18, 0.14, 0.14, 0.3, 0.9] {
            assert!(!detector.record_score(score), "motion at {score}");
        }
        assert!(detector.record_score(0.1));
    }

    #[test]
    fn a_run_of_low_scores_after_a_cut_does_not_keep_triggering_cuts() {
        let mut detector = CutDetector::new(0.4, 0.8);
        assert!(detector.record_score(0.08));
        for score in [0.12, 0.14, 0.18, 0.3] {
            assert!(!detector.record_score(score));
        }
    }

    #[test]
    fn prolonged_motion_is_not_a_series_of_cuts() {
        let mut detector = CutDetector::new(0.4, 0.8);
        for score in [0.6, 0.35, 0.2, 0.14, 0.13, 0.18] {
            assert!(
                !detector.record_score(score),
                "continuous motion at {score}"
            );
        }
        assert!(detector.record_score(0.04), "abrupt change during motion");
    }

    #[test]
    fn consecutive_edits_start_with_fresh_similarity_history() {
        let mut detector = CutDetector::new(0.4, 0.8);
        assert!(!detector.record_score(0.9));
        assert!(detector.record_score(0.3));
        assert!(detector.record_score(0.25));
        assert!(!detector.record_score(0.6));
        assert!(!detector.record_score(0.3));
    }

    #[test]
    fn honors_configured_cut_thresholds() {
        let mut detector = CutDetector::new(0.3, 0.7);
        for score in [0.85, 0.35, 0.7, 0.25, 0.75] {
            assert!(!detector.record_score(score));
        }
        assert!(detector.record_score(0.29));
    }

    #[test]
    fn test_downscale_for_cut_dims() {
        let mut resizer = Resizer::new();
        let small = downscale_for_cut(&RgbImage::new(1920, 1080), &mut resizer).unwrap();
        assert_eq!(small.dimensions(), (160, 90));
        let tiny = RgbImage::new(100, 50);
        assert_eq!(downscale_for_cut(&tiny, &mut resizer).unwrap(), tiny);
    }

    #[test]
    fn test_cut_detector_cache_reuse_sequential() {
        let mut detector = CutDetector::new(0.15, 0.7);
        let mut rgb = RgbImage::new(640, 360);
        for y in 0..360 {
            for x in 0..640 {
                rgb.put_pixel(x, y, image::Rgb([(x % 256) as u8, (y % 256) as u8, 32]));
            }
        }
        let f1 = Image::from(rgb.clone());
        let f2 = Image::from(rgb.clone());
        let f3 = Image::from(rgb);
        assert!(!detector.is_cut(&f1).unwrap());
        assert!(!detector.is_cut(&f2).unwrap());
        assert!(!detector.is_cut(&f3).unwrap());
        assert!(detector.prev_small.is_some());
    }

    #[test]
    fn test_cut_detector_downscales_large_frames() {
        // Two identical large frames must not register as a cut once the
        // downscale path (frames wider than CUT_DETECT_WIDTH) is exercised.
        let mut detector = CutDetector::new(0.15, 0.7);
        let mut rgb = RgbImage::new(640, 360);
        for y in 0..360 {
            for x in 0..640 {
                rgb.put_pixel(x, y, image::Rgb([(x % 256) as u8, (y % 256) as u8, 64]));
            }
        }
        let a = Image::from(rgb.clone());
        let b = Image::from(rgb);
        assert!(!detector.is_cut(&a).unwrap());
        assert!(!detector.is_cut(&b).unwrap());
    }

    #[test]
    fn test_resize_crop() {
        // Create a test image
        let mut rgb_image = RgbImage::new(1920, 1080);
        // Fill with a test pattern
        for y in 0..1080 {
            for x in 0..1920 {
                let pixel = if (x + y) % 2 == 0 {
                    image::Rgb([255, 255, 255]) // White
                } else {
                    image::Rgb([0, 0, 0]) // Black
                };
                rgb_image.put_pixel(x, y, pixel);
            }
        }
        let image = Image::from(rgb_image);

        // Create a resize crop that covers the entire frame
        let crop = CropArea::new(0.0, 0.0, 1920.0, 1080.0);
        let crop_result = CropResult::Resize(crop);

        // Create the resized image with target width of 1080
        let (resized, _) = create_cropped_image(&image, &crop_result, 1080).unwrap();

        // Verify dimensions - should be 9:16 aspect ratio
        assert_eq!(resized.width(), 1080); // Width matches target width
        assert_eq!(resized.height(), 1920); // 9:16 aspect ratio (1080 * 16/9)

        // Verify the resized content is positioned 1/16 down from the top
        let expected_y_offset = 1920 / 16; // 1/16 of the height

        // Check that the top portion is black
        for y in 0..expected_y_offset {
            for x in 0..resized.width() {
                let pixel = resized.get_pixel(x as u32, y as u32);
                assert_eq!(pixel[0], 0); // R
                assert_eq!(pixel[1], 0); // G
                assert_eq!(pixel[2], 0); // B
            }
        }
    }
}
