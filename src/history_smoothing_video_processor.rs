use crate::cli::Args;
use crate::crop;
use crate::history;
use crate::video_processor::{SmoothingTiming, VideoProcessor};
use crate::video_processor_utils;
use crate::video_sink::VideoSink;
use anyhow::Result;

/// Video processor that handles cropping with history smoothing
pub struct HistorySmoothingVideoProcessor {
    previous_crop: Option<crop::CropResult>,
    previous_object_count: usize,
    history: history::CropHistory,
}

impl HistorySmoothingVideoProcessor {
    /// Creates a new video processor
    pub fn new() -> Self {
        Self {
            previous_crop: None,
            previous_object_count: 0,
            history: history::CropHistory::new(),
        }
    }

    /// Processes frames from history with interpolated crops
    /// Returns the crop that was used for processing
    fn process_history_with_interpolation(
        &mut self,
        change_crop: &crop::CropResult,
        latest_crop: &crop::CropResult,
        interpolation_length: usize,
        use_crop_selection: bool,
        smooth_duration_frames: usize,
        viewer: &mut VideoSink,
        headless: bool,
    ) -> Result<crop::CropResult> {
        // We know self.previous_crop is Some at this point since this method is only called
        // when we have a previous crop
        let prev_crop = self.previous_crop.as_ref().unwrap();

        let crop_to_use = if use_crop_selection {
            if interpolation_length < smooth_duration_frames / 4 {
                prev_crop
            } else if crop::crop_types_different(prev_crop, change_crop) {
                if !crop::crop_types_different(prev_crop, latest_crop) {
                    prev_crop
                } else {
                    change_crop
                }
            } else {
                if crop::crop_types_different(prev_crop, latest_crop) {
                    change_crop
                } else {
                    crop::select_closest_crop(prev_crop, change_crop, latest_crop)
                }
            }
        } else {
            change_crop
        };

        let interpolated_crops = video_processor_utils::interpolate_crop_results(
            prev_crop,
            crop_to_use,
            interpolation_length,
        );

        let mut frame_index = 0;
        while let Some(frame) = self.history.pop_front() {
            let crop_result = if frame_index < interpolated_crops.len() {
                &interpolated_crops[frame_index]
            } else {
                crop_to_use
            };
            video_processor_utils::process_and_display_crop(
                &frame.image,
                crop_result,
                viewer,
                headless,
            )?;
            frame_index += 1;
        }

        Ok(crop_to_use.clone())
    }
}

impl VideoProcessor for HistorySmoothingVideoProcessor {
    /// Processes a single frame with smoothing logic
    fn process_frame_with_smoothing(
        &mut self,
        img: &usls::Image,
        latest_crop: &crop::CropResult,
        objects: &[&usls::Hbb],
        is_cut: bool,
        args: &Args,
        viewer: &mut VideoSink,
        timing: SmoothingTiming,
    ) -> Result<()> {
        let current_object_count = objects.len();
        let smooth_duration_frames = timing.window;
        debug_assert!(timing.frame_rate > 0.);
        if is_cut {
            video_processor_utils::debug_println(format_args!("is_cut"));
            self.finalize_processing(args, viewer)?;
            self.previous_crop = None;
        }
        let mut object_count = current_object_count;
        let crop_result: Option<crop::CropResult> = if let Some(prev_crop) = &self.previous_crop {
            let is_same_class =
                crop::is_crop_class_same(current_object_count, self.previous_object_count);
            let is_latest_crop_similar = crop::is_crop_similar(
                latest_crop,
                prev_crop,
                img.width() as f32,
                args.smooth_percentage,
            );
            if is_same_class && is_latest_crop_similar {
                video_processor_utils::debug_println(format_args!(
                    "is_same_class && is_latest_crop_similar"
                ));
                if !self.history.is_empty() {
                    while let Some(frame) = self.history.pop_front() {
                        video_processor_utils::process_and_display_crop(
                            &frame.image,
                            prev_crop,
                            viewer,
                            args.headless,
                        )?;
                    }
                }
                object_count = self.previous_object_count;
                Some(prev_crop.clone())
            } else {
                // Handle crop change without borrowing self mutably
                let mut crop_result: Option<crop::CropResult> = None;

                if self.history.is_empty() {
                    self.history
                        .add(latest_crop.clone(), img.clone(), current_object_count);
                } else {
                    let change_crop = self.history.peek_front().unwrap().crop.clone();
                    let change_object_count = self.history.peek_front().unwrap().object_count;

                    video_processor_utils::debug_println(format_args!(
                        "change_crop: {:?}",
                        change_crop
                    ));
                    video_processor_utils::debug_println(format_args!(
                        "change_object_count: {:?}",
                        change_object_count
                    ));

                    let is_change_crop_similar = crop::is_crop_similar(
                        latest_crop,
                        &change_crop,
                        img.width() as f32,
                        args.smooth_percentage,
                    );
                    let is_change_object_count_similar =
                        crop::is_crop_class_same(current_object_count, change_object_count);

                    video_processor_utils::debug_println(format_args!(
                        "is_change_crop_similar: {:?}",
                        is_change_crop_similar
                    ));
                    video_processor_utils::debug_println(format_args!(
                        "is_change_object_count_similar: {:?}",
                        is_change_object_count_similar
                    ));

                    if is_change_crop_similar && is_change_object_count_similar {
                        if self.history.len() == smooth_duration_frames {
                            let crop_to_use = self.process_history_with_interpolation(
                                &change_crop,
                                latest_crop,
                                self.history.len(),
                                false, // don't use crop selection logic, just use change_crop
                                smooth_duration_frames,
                                viewer,
                                args.headless,
                            )?;
                            crop_result = Some(crop_to_use);
                        } else {
                            self.history
                                .add(change_crop.clone(), img.clone(), change_object_count);
                        }
                    } else {
                        let crop_to_use = self.process_history_with_interpolation(
                            &change_crop,
                            latest_crop,
                            self.history.len(),
                            true, // use crop selection logic
                            smooth_duration_frames,
                            viewer,
                            args.headless,
                        )?;
                        crop_result = Some(crop_to_use);
                    }
                }
                crop_result
            }
        } else {
            object_count = current_object_count;
            Some(latest_crop.clone())
        };

        if let Some(crop_result) = crop_result {
            self.previous_crop = Some(crop_result.clone());
            self.previous_object_count = object_count;
            video_processor_utils::process_and_display_crop(
                img,
                &crop_result,
                viewer,
                args.headless,
            )?;
        }
        Ok(())
    }

    /// Override debug info to include history-specific information
    fn print_debug_info(
        &self,
        objects: &[&usls::Hbb],
        latest_crop: &crop::CropResult,
        is_graphic: bool,
    ) {
        video_processor_utils::print_default_debug_info(objects, latest_crop, is_graphic);
        video_processor_utils::debug_println(format_args!(
            "previous_crop: {:?}",
            self.previous_crop
        ));
        video_processor_utils::debug_println(format_args!(
            "history length: {:?}",
            self.history.len()
        ));
        video_processor_utils::debug_println(format_args!(
            "current_object_count: {}, previous_object_count: {}",
            objects.len(),
            self.previous_object_count
        ));
    }

    /// Finalizes processing by handling any remaining frames in history
    fn finalize_processing(&mut self, args: &Args, viewer: &mut VideoSink) -> Result<()> {
        // Process any remaining frames in the history
        if !self.history.is_empty() {
            video_processor_utils::debug_println(format_args!(
                "Finalizing processing: {} frames remaining in history",
                self.history.len()
            ));

            // Use the previous crop for all remaining frames
            if let Some(prev_crop) = &self.previous_crop {
                while let Some(frame) = self.history.pop_front() {
                    video_processor_utils::process_and_display_crop(
                        &frame.image,
                        prev_crop,
                        viewer,
                        args.headless,
                    )?;
                }
            }
        }
        Ok(())
    }
}
