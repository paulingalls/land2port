use crate::cli::Args;
use crate::crop::{self, CropArea, CropResult};
use crate::followed_faces;
use crate::history::{CropHistory, FrameData, ResolvedTarget};
use crate::video_processor::{SmoothingTiming, VideoProcessor};
use crate::video_processor_utils;
use crate::video_sink::VideoSink;
use anyhow::Result;
use std::collections::VecDeque;

mod opening_split;
mod pan;
mod refused_split;
use pan::Pan;

#[derive(Default)]
pub struct HistorySmoothingVideoProcessor {
    camera: Option<CropResult>,
    camera_count: usize,
    crop_before_graphic: Option<CropResult>,
    history: CropHistory,
    waiting: VecDeque<(FrameData, ResolvedTarget)>,
    extra_lookahead: usize,
    opening_pair_until: usize,
    departure_start: Option<usize>,
    last_emitted_target: Option<CropArea>,
    emitted: usize,
    pan: Option<Pan>,
    travelling: bool,
    timing: Option<SmoothingTiming>,
}

impl HistorySmoothingVideoProcessor {
    pub fn new() -> Self {
        Self::default()
    }

    fn next_crop(&mut self, timing: SmoothingTiming, args: &Args) -> CropResult {
        if self.emitted < self.opening_pair_until {
            return self.camera.as_ref().expect("opening pair crop").clone();
        }
        let threshold = args.smooth_percentage;
        let frames = &self.history;
        let frame = &frames[0];
        let departure = frame.departure.as_ref().and_then(|departure| {
            if matches!(frame.crop, CropResult::Resize(_)) {
                return None;
            }
            match &departure.centre {
                CropResult::Single(area) => Some((departure.start, area)),
                _ => unreachable!("departure must centre a single crop"),
            }
        });
        if let Some((start, centre)) = departure {
            if self.departure_start != Some(start) {
                self.pan = match &self.camera {
                    Some(CropResult::Single(camera)) => Some(Pan::new(
                        camera, centre, (timing.frame_rate * DEPARTURE_PAN_SECONDS).ceil() as usize,
                    )),
                    _ => None,
                };
                self.departure_start = Some(start);
                self.last_emitted_target = Some(centre.clone());
            }
        } else if self.departure_start.take().is_some() {
            self.pan = None;
        }
        if let Some(target) = &frame.counted {
            self.last_emitted_target = Some(target.clone());
        }
        let target = match &frame.crop {
            CropResult::Single(_) => self.last_emitted_target.as_ref().map_or_else(
                || frame.crop.clone(),
                |target| CropResult::Single(target.clone()),
            ),
            other => other.clone(),
        };
        let Some(camera) = &self.camera else {
            return self.opening_single(timing, args).unwrap_or(target);
        };
        if let (CropResult::Single(area), CropResult::Single(_)) = (camera, &target) {
            if self.pan.is_none() && departure.is_none() {
                self.pan = pan::start_pan(
                    area, frames, self.travelling, self.last_emitted_target.as_ref(), timing, args, &[],
                );
            }
            return pan::step(&mut self.pan, &mut self.travelling, area);
        }

        let confirmed_graphic_transition = crate::graphics::enabled(args)
            && (matches!(camera, CropResult::Resize(_)) || matches!(target, CropResult::Resize(_)));
        let selected = if confirmed_graphic_transition {
            target.clone()
        } else {
            let selected =
                select_layout(frames, camera, self.camera_count, timing.window, threshold);
            // `--no-follow` promises 0.5.0 output, which kept brief splits.
            let refuse_split = followed_faces::enabled(args)
                && matches!((camera, &selected), (CropResult::Single(_), CropResult::Stacked(..)))
                && !self.split_lasts(timing.window);
            if refuse_split || self.keep_current_split(camera, &selected, timing.window, args) {
                camera.clone()
            } else {
                selected
            }
        };
        if let (CropResult::Single(area), CropResult::Single(_), CropResult::Stacked(..)) =
            (camera, &selected, &frame.crop)
            && departure.is_none()
            && args.min_split_duration > 0.
            && args.use_stack_crop
            && followed_faces::enabled(args)
        {
            let queued = frames.iter().chain(self.waiting.iter().map(|(frame, _)| frame));
            let reference = self.last_emitted_target.as_ref().unwrap_or(area);
            let (picks, next) = refused_split::continuation(queued, reference);
            let width = frame.image.width() as f32;
            // Leaving a crop the shot is about to return to reads as a lurch, unless
            // staying would lose the person.
            let returns = self.pan.is_none()
                && (picks.len() as f64) < timing.frame_rate * MINIMUM_EXCURSION_SECONDS
                && next.is_some_and(|next| next.is_within_percentage(area, width, threshold))
                && picks.iter().flatten().all(|(_, face)| {
                    (area.x..=area.x + area.width).contains(&face.cx())
                });
            if let Some((target, face)) = picks.first().and_then(Option::as_ref)
                && refused_split::shows_face(area, face)
                && !returns
            {
                self.last_emitted_target = Some(target.clone());
                if self.pan.is_none() {
                    self.pan = pan::start_pan(
                        area, frames, self.travelling, Some(target), timing, args, &picks,
                    );
                }
                return pan::step(&mut self.pan, &mut self.travelling, area);
            }
        }
        if crop::crop_types_different(camera, &selected) {
            self.pan = None;
            self.travelling = false;
            if matches!(selected, CropResult::Resize(_)) {
                self.crop_before_graphic = Some(camera.clone());
            } else if matches!(camera, CropResult::Resize(_)) {
                let before_graphic = self.crop_before_graphic.take();
                if let Some(held) = before_graphic.filter(|_| frame.object_count == 0) {
                    return match held {
                        CropResult::Single(_) => self
                            .last_emitted_target
                            .as_ref()
                            .map_or(held, |target| CropResult::Single(target.clone())),
                        _ => held,
                    };
                }
            }
        }
        if matches!(selected, CropResult::Single(_)) && !matches!(camera, CropResult::Single(_)) {
            return target;
        }
        selected
    }

    fn split_horizon(&self, window: usize) -> usize {
        (window + 1).max(window + self.extra_lookahead)
    }

    fn keep_current_split(
        &self,
        camera: &CropResult,
        selected: &CropResult,
        window: usize,
        args: &Args,
    ) -> bool {
        if !followed_faces::enabled(args)
            || args.min_split_duration == 0.
            || !matches!((camera, selected), (CropResult::Stacked(..), CropResult::Stacked(..)))
        {
            return false;
        }
        let width = self.history[0].image.width() as f32;
        let similar = |target| crop::is_crop_similar(camera, target, width, args.smooth_percentage);
        if similar(selected) {
            return false;
        }

        let required = (window / 4).max(2);
        let frames = self.history.iter().chain(self.waiting.iter().map(|(frame, _)| frame));
        let mut run = 0;
        frames.take(self.split_horizon(window)).any(|frame| {
            run = if similar(&frame.crop) { run + 1 } else { 0 };
            run >= required
        })
    }

    fn split_lasts(&self, window: usize) -> bool {
        let required = self.split_horizon(window);
        let frames = self.history.iter().chain(self.waiting.iter().map(|(frame, _)| frame));
        let mut gap = 0;
        // Retain the original endpoint check so a gap there cannot start a split earlier.
        self.history.len() > window
            && matches!(self.history[window].crop, CropResult::Stacked(..))
            && self.history.len() + self.waiting.len() >= required
            && frames.take(required).enumerate().all(|(index, frame)| match frame.crop {
                CropResult::Stacked(..) => {
                    gap = 0;
                    true
                }
                CropResult::Resize(_) => false,
                CropResult::Single(_) => {
                    gap += 1;
                    index + 1 < required && gap < (window / 4).max(1)
                }
            })
    }

    fn ingest(
        &mut self,
        frame: FrameData,
        latest: &ResolvedTarget,
        args: &Args,
        viewer: &mut VideoSink,
        timing: SmoothingTiming,
    ) -> Result<()> {
        if let Some(start) = latest.cancelled_departure {
            for frame in &mut self.history {
                if frame.departure.as_ref().is_some_and(|departure| departure.start == start) {
                    frame.departure = None;
                }
            }
        }
        if let Some(departure) = latest.departure.as_ref().filter(|_| latest.departure_confirmed) {
            for frame in self.history.iter_mut().skip(departure.start.saturating_sub(self.emitted))
            {
                frame.departure = Some(departure.clone());
            }
        }
        self.history.push_back(frame);
        let mut starts_track = latest.starts_track;
        for (index, area) in &latest.supported {
            if let Some(queued) = index.checked_sub(self.emitted).and_then(|i| self.history.get_mut(i)) {
                queued.counted = Some(area.clone());
                queued.starts_track = std::mem::take(&mut starts_track);
                queued.crop = CropResult::Single(area.clone());
                queued.object_count = queued.objects.len();
            }
        }
        if self.history.len() > timing.window {
            self.emit(args, viewer, timing)?;
        }
        Ok(())
    }

    fn emit(&mut self, args: &Args, viewer: &mut VideoSink, timing: SmoothingTiming) -> Result<()> {
        let crop = self.next_crop(timing, args);
        let frame = self.history.pop_front().unwrap();
        if video_processor_utils::is_debug_enabled() {
            let centres: Vec<_> = frame.objects.iter().map(usls::Hbb::cx).collect();
            println!("emitted_crop: {:?}, target: {:?}, centres: {:?}", crop, frame.crop, centres);
        }
        video_processor_utils::process_and_display_crop(
            &frame.image,
            &crop,
            viewer,
            args.headless,
        )?;
        if self.camera.as_ref() != Some(&crop) && frame.object_count > 0 {
            self.camera_count = frame.object_count;
        }
        self.camera = Some(crop);
        self.emitted += 1;
        Ok(())
    }
}

const DEPARTURE_PAN_SECONDS: f64 = 1.0;
const MINIMUM_EXCURSION_SECONDS: f64 = 1.0;

fn select_layout(
    frames: &CropHistory,
    camera: &CropResult,
    camera_count: usize,
    window: usize,
    threshold: f32,
) -> CropResult {
    let first = &frames[0];
    let width = first.image.width() as f32;
    let similar = |a: &FrameData, b: &FrameData| {
        crop::is_crop_similar(&a.crop, &b.crop, width, threshold)
            && (b.object_count == 0
                || a.object_count == 0
                || crop::is_crop_class_same(a.object_count, b.object_count))
    };
    if crop::is_crop_similar(camera, &first.crop, width, threshold)
        && (first.object_count == 0 || crop::is_crop_class_same(camera_count, first.object_count))
    {
        return camera.clone();
    }
    let departure = frames.iter().position(|frame| !similar(first, frame));
    if crop::crop_types_different(camera, &first.crop)
        && !matches!(camera, CropResult::Resize(_))
        && !matches!(first.crop, CropResult::Resize(_))
    {
        // Held targets during a loss cannot confirm a change of subject layout.
        let evidence = frames
            .range(..departure.unwrap_or(frames.len()))
            .filter(|frame| frame.object_count > 0)
            .count();
        if evidence < (window / 4).max(2) {
            return camera.clone();
        }
    }
    match departure {
        Some(i) if i < (window / 4).max(1) => camera.clone(),
        Some(i) if crop::crop_types_different(camera, &first.crop) => {
            if crop::crop_types_different(camera, &frames[i].crop) {
                first.crop.clone()
            } else {
                camera.clone()
            }
        }
        Some(i) if !crop::crop_types_different(camera, &frames[i].crop) => {
            crop::select_closest_crop(camera, &first.crop, &frames[i].crop).clone()
        }
        None if frames.len() < (window / 4).max(1) => camera.clone(),
        _ => first.crop.clone(),
    }
}

impl VideoProcessor for HistorySmoothingVideoProcessor {
    fn uses_history(&self) -> bool {
        true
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
    ) -> Result<()> {
        if is_cut {
            video_processor_utils::debug_println(format_args!("is_cut"));
            self.finalize_processing(args, viewer)?;
            *self = Self::new();
        }
        if self.timing.is_none() && args.use_stack_crop && followed_faces::enabled(args) {
            let minimum_frames = (args.min_split_duration * timing.frame_rate).ceil() as usize;
            self.extra_lookahead = minimum_frames.saturating_sub(timing.window);
        }
        self.timing = Some(timing);
        let frame = FrameData {
            crop: latest.crop.clone(),
            image: img.clone(),
            object_count: if latest.detected { objects.len() } else { 0 },
            objects: objects.iter().map(|&object| object.clone()).collect(),
            counted: None,
            starts_track: false,
            small_second: latest.small_second,
            departure: latest.departure.clone(),
        };
        if self.extra_lookahead == 0 {
            return self.ingest(frame, latest, args, viewer, timing);
        }
        self.waiting.push_back((frame, latest.clone()));
        if self.waiting.len() > self.extra_lookahead {
            let (frame, latest) = self.waiting.pop_front().unwrap();
            self.ingest(frame, &latest, args, viewer, timing)?;
        }
        Ok(())
    }

    fn finalize_processing(&mut self, args: &Args, viewer: &mut VideoSink) -> Result<()> {
        if let Some(timing) = self.timing {
            while let Some((frame, latest)) = self.waiting.pop_front() {
                self.ingest(frame, &latest, args, viewer, timing)?;
            }
            while !self.history.is_empty() {
                self.emit(args, viewer, timing)?;
            }
        }
        Ok(())
    }
}
