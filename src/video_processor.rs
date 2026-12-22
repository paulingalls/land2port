use crate::caption_layout::CaptionLayout;
use crate::cli::Args;
use crate::config;
use crate::crop;
use crate::image::CutDetector;
use crate::metrics;
use crate::still_faces::{DetectedFrame, StillFaces};
use crate::video_processor_utils;
use crate::video_sink::VideoSink;
use crate::video_source::VideoSource;
use anyhow::Result;
use std::borrow::Cow;
use usls::{
    Annotator, Config, HbbStyle, Model, ObbStyle,
    models::{DB, YOLO},
    perf_chart,
};

impl DetectedFrame {
    fn new(image: usls::Image, detection: usls::Y, is_cut: bool, args: &Args) -> Self {
        let objects = video_processor_utils::extract_objects_above_threshold(
            &detection,
            &args.object,
            args.object_prob_threshold,
        );
        Self {
            image,
            objects: objects.into_iter().cloned().collect(),
            detection,
            is_cut,
        }
    }

    pub(crate) fn crop_objects(&self, args: &Args) -> Vec<&usls::Hbb> {
        // A stationary poster must not set the area threshold for a real speaker.
        video_processor_utils::filter_small_relative_objects(
            self.objects.iter().collect(),
            &args.object,
            args.min_area_ratio,
        )
    }
}

pub struct ProcessedVideo {
    /// Source time corresponding to output time zero, in seconds.
    pub origin: f64,
    pub caption_layout: CaptionLayout,
}

pub trait VideoProcessor {
    fn process_video(&mut self, args: &Args, processed_video: &str) -> Result<ProcessedVideo> {
        let config = config::build_config(args)?;
        let mut model = YOLO::new(config.commit()?)?;

        // build ocr model
        let ocr_config = Config::ppocr_det_v5_mobile()
            .with_model_dtype(usls::DType::Fp16)
            .with_model_device(args.device.parse()?);
        let mut text_model = DB::new(ocr_config.commit()?)?;

        let source = VideoSource::open(&args.source, model.batch() as _)?;
        // The smoothing window still uses a representative frame rate.
        let frame_rate = f64::from(source.rate).clamp(1., 240.);
        let smooth_duration_frames = if args.smooth_duration > 0.0 {
            (args.smooth_duration * frame_rate as f32).round() as usize
        } else {
            0
        };

        let mut still_faces = StillFaces::new(frame_rate);
        let mut cut_detector = CutDetector::new(args.cut_similarity, args.cut_start);
        let detect_cuts = args.object == "face" || smooth_duration_frames > 0;

        let mut viewer = VideoSink::new(processed_video, source.rate, source.time_base);

        // build annotator
        let annotator = Annotator::default()
            .with_obb_style(ObbStyle::default().with_draw_fill(true))
            .with_hbb_style(
                HbbStyle::default()
                    .with_draw_fill(true)
                    .with_palette(&usls::Color::palette_coco_80()),
            );

        let textannotator = Annotator::default().with_hbb_style(
            HbbStyle::default()
                .with_visible(false)
                .with_text_visible(false)
                .with_thickness(1)
                .show_confidence(false)
                .show_id(false)
                .show_name(false),
        );

        let mut render = |frame: DetectedFrame, viewer: &mut VideoSink| -> Result<()> {
            let image = &frame.image;
            let objects = frame.crop_objects(args);
            let is_cut = frame.is_cut;
            // Only the annotated (non-headless) path needs an owned image;
            // headless borrows the source frame to skip a full clone.
            let mut img: Cow<usls::Image> = if !args.headless {
                Cow::Owned(annotator.annotate(image, &frame.detection)?)
            } else {
                Cow::Borrowed(image)
            };

            let is_graphic = if (objects.is_empty() && args.keep_text) || args.prioritize_text {
                let ys = metrics::time("ocr", || text_model.forward(std::slice::from_ref(image)))?;

                if !ys[0].hbbs.is_empty() {
                    if !args.headless {
                        img = Cow::Owned(textannotator.annotate(&img, &ys[0])?);
                    }
                    video_processor_utils::is_graphic_area_above_threshold(
                        ys[0].hbbs.iter(),
                        image.width() as f32,
                        image.height() as f32,
                        args.text_area_threshold,
                        args.text_prob_threshold,
                    )
                } else {
                    false
                }
            } else {
                false
            };

            let latest_crop = if args.prioritize_text && is_graphic {
                crop::CropResult::Resize(crop::CropArea::new(
                    0.0,
                    0.0,
                    img.width() as f32,
                    img.height() as f32,
                ))
            } else {
                crop::calculate_crop(
                    args.use_stack_crop,
                    is_graphic,
                    img.width() as f32,
                    img.height() as f32,
                    &objects,
                )?
            };

            // Print debug information
            self.print_debug_info(&objects, &latest_crop, is_graphic);

            if smooth_duration_frames > 0 {
                self.process_frame_with_smoothing(
                    &img,
                    &latest_crop,
                    objects.len(),
                    is_cut,
                    args,
                    viewer,
                    smooth_duration_frames,
                )?;
            } else {
                video_processor_utils::process_and_display_crop(
                    &img,
                    &latest_crop,
                    viewer,
                    args.headless,
                )?;
            }

            Ok(())
        };

        let mut origin = None;
        while let Some(batch) = metrics::time("decode", || source.next_batch())? {
            origin = origin.or(batch.origin);
            let images = batch.images;
            metrics::inc("frames_decoded", images.len() as u64);

            if viewer.is_window_exist_and_closed()
                || matches!(viewer.wait_key(1), Some(usls::Key::Escape))
            {
                break;
            }

            viewer.queue_times(batch.times);
            let detections = metrics::time("detect", || model.forward(&images))?;

            anyhow::ensure!(
                images.len() == detections.len(),
                "detector returned a different number of results than input frames"
            );
            for (image, detection) in images.into_iter().zip(detections) {
                let is_cut = detect_cuts && cut_detector.is_cut(&image)?;
                let frame = DetectedFrame::new(image, detection, is_cut, args);
                if args.object == "face" {
                    for ready in still_faces.push(frame, args) {
                        render(ready, &mut viewer)?;
                    }
                } else {
                    render(frame, &mut viewer)?;
                }
            }
        }
        for ready in still_faces.finish() {
            render(ready, &mut viewer)?;
        }
        self.finalize_processing(args, &mut viewer)?;

        // Surface an empty/unreadable source here, rather than letting main.rs
        // fail later on a missing output file with a confusing copy error.
        if viewer.frame_count() == 0 {
            anyhow::bail!("no frames were written from source {}", args.source);
        }

        viewer.finalize()?;

        perf_chart();

        Ok(ProcessedVideo {
            origin: origin.unwrap_or(0) as f64 * f64::from(source.time_base),
            caption_layout: viewer.take_caption_layout(),
        })
    }

    /// Processes a single frame with smoothing logic (to be implemented by concrete processors)
    fn process_frame_with_smoothing(
        &mut self,
        img: &usls::Image,
        latest_crop: &crop::CropResult,
        object_count: usize,
        is_cut: bool,
        args: &Args,
        viewer: &mut VideoSink,
        smooth_duration_frames: usize,
    ) -> Result<()>;

    /// Finalizes processing by handling any remaining frames in history (to be implemented by concrete processors)
    fn finalize_processing(&mut self, _args: &Args, _viewer: &mut VideoSink) -> Result<()> {
        // Default implementation does nothing
        Ok(())
    }

    /// Prints debug information (can be overridden by concrete processors)
    fn print_debug_info(
        &self,
        objects: &[&usls::Hbb],
        latest_crop: &crop::CropResult,
        is_graphic: bool,
    ) {
        video_processor_utils::print_default_debug_info(objects, latest_crop, is_graphic);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history_smoothing_video_processor::HistorySmoothingVideoProcessor;
    use crate::simple_smoothing_video_processor::SimpleSmoothingVideoProcessor;
    use argh::FromArgs;
    use image::{Rgb, RgbImage};

    #[test]
    fn a_stationary_poster_cannot_set_the_size_threshold_for_a_moving_face() {
        let args = Args::from_args(&["land2port"], &["--use-stack-crop"]).unwrap();
        let mut tracker = StillFaces::new(2.);
        let mut count = 0;
        for i in 0..6 {
            let image = usls::Image::from(RgbImage::from_fn(640, 360, |x, _| {
                Rgb([if x > 400 { i * 20 } else { 0 }; 3])
            }));
            let mut detection = usls::Y::default();
            for face in [
                usls::Hbb::from_xywh(10., 10., 300., 300.),
                usls::Hbb::from_xywh(500., 100., 60., 60.),
            ] {
                detection
                    .hbbs
                    .push(face.with_name("face").with_confidence(0.95));
            }
            let frame = DetectedFrame::new(image, detection, false, &args);
            for ready in tracker.push(frame, &args) {
                let objects = ready.crop_objects(&args);
                assert_eq!(objects.len(), 1);
                assert_eq!(objects[0].xmin(), 500.);
                count += 1;
            }
        }
        assert_eq!(count, 6);
    }

    // A white stripe is visible only when the crop moves to the new position.
    fn render_cuts(
        mut processor: impl VideoProcessor,
        positions: &[(f32, bool)],
        stripe: u32,
    ) -> Vec<u8> {
        let args = Args::from_args(&["land2port"], &["--headless"]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cuts.mp4");
        let mut sink = VideoSink::new(&path, (6, 1).into(), (1, 6).into());
        sink.queue_times(
            (0..positions.len() as i64)
                .map(|pts| crate::video_source::Timing { pts, duration: 1 })
                .collect(),
        );
        let img = usls::Image::from(RgbImage::from_fn(320, 72, |x, _| {
            Rgb([if x >= stripe { 255 } else { 0 }; 3])
        }));
        for &(x, cut) in positions {
            let crop = crop::CropResult::Single(crop::CropArea::new(x, 0., 54., 72.));
            processor
                .process_frame_with_smoothing(&img, &crop, 1, cut, &args, &mut sink, 4)
                .unwrap();
        }
        processor.finalize_processing(&args, &mut sink).unwrap();
        sink.finalize().unwrap();
        let output = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&path)
            .args(["-f", "rawvideo", "-pix_fmt", "gray", "-"])
            .output()
            .unwrap();
        assert!(output.status.success());
        output
            .stdout
            .as_chunks::<{ 72 * 128 }>()
            .0
            .iter()
            .map(|f| f[50 * 72 + 60])
            .collect()
    }

    #[test]
    fn simple_smoothing_resets_even_for_a_small_change_at_a_cut() {
        let values = render_cuts(
            SimpleSmoothingVideoProcessor::new(),
            &[(0., false), (20., false), (20., true)],
            55,
        );
        assert!(
            matches!(values.as_slice(), [0..=10, 0..=10, 245..=255]),
            "{values:?}"
        );
    }

    #[test]
    fn new_scene_cannot_steer_buffered_frames_from_the_old_scene() {
        let values = render_cuts(
            HistorySmoothingVideoProcessor::new(),
            &[(0., false), (200., false), (200., true)],
            150,
        );
        assert!(
            matches!(values.as_slice(), [0..=10, 0..=10, 245..=255]),
            "{values:?}"
        );
    }
}
