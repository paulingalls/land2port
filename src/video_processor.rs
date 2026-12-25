use crate::caption_layout::CaptionLayout;
use crate::cli::Args;
use crate::config;
use crate::crop;
use crate::followed_faces::FollowedFaces;
use crate::graphics::{self, GraphicFrame, GraphicShot, Graphics};
use crate::history::{ResolvedTarget, ShotTarget};
use crate::image::CutDetector;
use crate::joint_model::JointModel;
use crate::metrics;
use crate::still_faces::{DetectedFrame, StillFaces};
use crate::subtitles::{self, ShotLayouts};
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
    fn new(
        image: usls::Image,
        detection: usls::Y,
        is_cut: bool,
        args: &Args,
        followed: &mut FollowedFaces,
        pts: i64,
        joint: Option<impl FnOnce(&usls::Image) -> Result<Vec<usls::Hbb>>>,
    ) -> Result<Self> {
        let source = &image;
        let objects = followed.select(&detection, args, pts, is_cut, joint.map(|detect| move || detect(source)))?;
        Ok(Self { image, objects, detection, is_cut })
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

#[derive(Clone, Copy)]
pub(crate) struct SmoothingTiming {
    pub window: usize,
    pub frame_rate: f64,
}

fn render_frame(
    processor: &mut (impl VideoProcessor + ?Sized),
    target: &mut ShotTarget,
    img: &usls::Image,
    objects: &[&usls::Hbb],
    is_graphic: bool,
    is_cut: bool,
    args: &Args,
    viewer: &mut VideoSink,
    timing: SmoothingTiming,
) -> Result<()> {
    let reduced_faces = if args.use_stack_crop && crate::followed_faces::enabled(args) {
        crop::layout_faces(objects, img.width())
    } else {
        None
    };
    let layout_objects = reduced_faces.as_ref().map_or(objects, |faces| faces.as_slice());
    let history_window = if processor.uses_history() { timing.window } else { 0 };
    let mut latest = target.resolve(
        layout_objects, is_graphic, is_cut, img, args, timing.frame_rate, history_window,
    )?;
    latest.small_second = reduced_faces.as_ref().is_some_and(|faces| faces.dropped_by_area())
        && matches!(latest.crop, crop::CropResult::Single(_));
    processor.print_debug_info(objects, &latest.crop, is_graphic);

    if timing.window > 0 {
        processor.process_frame_with_smoothing(
            img,
            &latest,
            layout_objects,
            is_cut,
            args,
            viewer,
            timing,
        )?;
    } else {
        video_processor_utils::process_and_display_crop(
            img,
            &latest.crop,
            viewer,
            args.headless,
        )?;
    }

    Ok(())
}

fn observe_text(model: &mut usls::Runtime<DB>, image: &usls::Image, args: &Args) -> Result<(bool, Option<usls::Y>)> {
    let mut detections = metrics::time("ocr", || {
        model.forward(std::slice::from_ref(image))
    })?;
    let text = detections.remove(0);
    if text.hbbs.is_empty() {
        return Ok((false, None));
    }
    let text_area_passes = video_processor_utils::is_graphic_area_above_threshold(
        text.hbbs.iter(),
        image.width() as f32,
        image.height() as f32,
        args.text_area_threshold,
        args.text_prob_threshold,
    );
    Ok((text_area_passes, Some(text)))
}

fn apply_subtitle_layout(ready: &mut GraphicFrame, layouts: &mut ShotLayouts) -> Result<()> {
    ready.is_graphic |= layouts.letterbox()?;
    Ok(())
}

pub trait VideoProcessor {
    fn process_video(&mut self, args: &Args, processed_video: &str) -> Result<ProcessedVideo> {
        let mut joint = JointModel::load(args)?;
        let mut subtitle_layouts = if graphics::enabled(args) {
            subtitles::scan(args)?
        } else {
            None
        };
        let config = config::build_config(args)?;
        let mut model = YOLO::new(config.commit()?)?;

        // build ocr model
        let ocr_config = Config::ppocr_det_v5_mobile()
            .with_model_dtype(usls::DType::Fp16)
            .with_model_device(args.device.parse()?);
        let mut text_model = DB::new(ocr_config.commit()?)?;

        let classifier = graphics::enabled(args).then(Graphics::new).transpose()?;

        let source = VideoSource::open(&args.source, model.batch() as _)?;
        // The smoothing window still uses a representative frame rate.
        let frame_rate = f64::from(source.rate).clamp(1., 240.);
        let smooth_duration_frames = if args.smooth_duration > 0.0 {
            ((args.smooth_duration * frame_rate as f32).round() as usize).max(1)
        } else {
            0
        };

        let timing = SmoothingTiming { window: smooth_duration_frames, frame_rate };
        let mut graphics = classifier.map(|classifier| (GraphicShot::new(frame_rate), classifier));
        let mut followed = FollowedFaces::new(source.time_base);
        let mut still_faces = StillFaces::new(frame_rate);
        let mut cut_detector = CutDetector::new(args.cut_similarity, args.cut_start);
        let mut target = ShotTarget::default();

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

        let mut render = |mut ready: GraphicFrame, viewer: &mut VideoSink| -> Result<()> {
            if let Some(layouts) = &mut subtitle_layouts {
                apply_subtitle_layout(&mut ready, layouts)?;
            }
            let frame = &ready.frame;
            let image = &frame.image;
            let objects = ready.crop_objects(args);
            let is_graphic = ready.is_graphic;
            let is_cut = frame.is_cut;
            // Only the annotated (non-headless) path needs an owned image;
            // headless borrows the source frame to skip a full clone.
            let mut img: Cow<usls::Image> = if !args.headless {
                Cow::Owned(annotator.annotate(image, &frame.detection)?)
            } else {
                Cow::Borrowed(image)
            };

            if let Some(text) = ready.text.as_ref().filter(|_| !args.headless) {
                img = Cow::Owned(textannotator.annotate(&img, text)?);
            }

            render_frame(self, &mut target, &img, &objects, is_graphic, is_cut, args, viewer, timing)
        };

        let mut deliver = |frame: DetectedFrame, viewer: &mut VideoSink| -> Result<()> {
            let (text_area_passes, text) = if args.prioritize_text
                || (graphics.is_some() && !graphics::has_subject(&frame, args))
            {
                observe_text(&mut text_model, &frame.image, args)?
            } else {
                (false, None)
            };
            if let Some((shot, classifier)) = &mut graphics {
                for ready in shot.push(frame, text, text_area_passes, args, |image| {
                    metrics::time("graphics", || classifier.probability(image))
                })? {
                    render(ready, viewer)?;
                }
            } else {
                render(GraphicFrame { frame, text, is_graphic: text_area_passes }, viewer)?;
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

            viewer.queue_times(batch.times.clone());
            let detections = metrics::time("detect", || model.forward(&images))?;

            anyhow::ensure!(
                images.len() == detections.len(),
                "detector returned a different number of results than input frames"
            );
            for (index, (image, detection)) in images.into_iter().zip(detections).enumerate() {
                let is_cut = cut_detector.is_cut(&image)?;
                let frame = DetectedFrame::new(
                    image, detection, is_cut, args, &mut followed, batch.times[index].pts,
                    joint.as_mut().map(|model| move |image: &usls::Image| model.detect(image)),
                )?;
                if args.object == "face" {
                    for ready in still_faces.push(frame, args) {
                        deliver(ready, &mut viewer)?;
                    }
                } else {
                    deliver(frame, &mut viewer)?;
                }
            }
        }
        for ready in still_faces.finish() {
            deliver(ready, &mut viewer)?;
        }
        if let Some((shot, _)) = &mut graphics {
            for ready in shot.finish() {
                render(ready, &mut viewer)?;
            }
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
    fn uses_history(&self) -> bool {
        false
    }

    fn process_frame_with_smoothing(
        &mut self,
        img: &usls::Image,
        latest: &ResolvedTarget,
        objects: &[&usls::Hbb],
        is_cut: bool,
        args: &Args,
        viewer: &mut VideoSink,
        timing: SmoothingTiming,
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
    use argh::FromArgs;
    use image::{Rgb, RgbImage};

    #[test]
    fn a_stationary_poster_cannot_set_the_size_threshold_for_a_moving_face() {
        let args = Args::from_args(&["land2port"], &["--use-stack-crop"]).unwrap();
        let mut tracker = StillFaces::new(2.);
        let mut followed = FollowedFaces::new((1, 2).into());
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
            let frame = DetectedFrame::new(image, detection, false, &args, &mut followed, i64::from(i), Some(|_: &usls::Image| Ok(Vec::new()))).unwrap();
            for ready in tracker.push(frame, &args) {
                let objects = ready.crop_objects(&args);
                assert_eq!(objects.len(), 1);
                assert_eq!(objects[0].xmin(), 500.);
                count += 1;
            }
        }
        assert_eq!(count, 6);
    }
}

#[cfg(test)]
mod render_tests;

#[cfg(test)]
mod graphic_tests;

#[cfg(test)]
mod framing_tests;

#[cfg(test)]
mod departure_tests;

#[cfg(test)]
mod subtitle_tests;

#[cfg(test)]
mod followed_face_tests;

#[cfg(test)]
mod follow_tests;
