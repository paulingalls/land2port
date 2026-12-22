use crate::cli::Args;
use crate::crop::{self, CropArea, CropResult};
use crate::history::{CropHistory, FrameData};
use crate::video_processor::{SmoothingTiming, VideoProcessor};
use crate::video_processor_utils;
use crate::video_sink::VideoSink;
use anyhow::Result;

#[derive(Default)]
pub struct HistorySmoothingVideoProcessor {
    camera: Option<CropResult>,
    camera_count: usize,
    crop_before_graphic: Option<CropResult>,
    history: CropHistory,
    confirmed: Option<CropArea>,
    candidate: Option<(usize, CropArea)>,
    last_emitted_target: Option<CropArea>,
    emitted: usize,
    pan: Option<Pan>,
    travelling: bool,
    timing: Option<SmoothingTiming>,
}

struct Pan {
    start: f32,
    target: CropArea,
    intervals: usize,
    elapsed: usize,
}

impl Pan {
    fn x_at(&self, interval: usize) -> f32 {
        let fraction = interval.min(self.intervals) as f32 / self.intervals as f32;
        self.start + fraction * (self.target.x - self.start)
    }

    fn contains<'a>(&self, frames: impl Iterator<Item = (usize, &'a FrameData)>) -> bool {
        frames
            .filter_map(|(i, frame)| Some((i, frame, frame.counted.as_ref()?)))
            .all(|(i, frame, target)| {
                let x = self.x_at(i + 1);
                frame
                    .centres
                    .iter()
                    .copied()
                    .filter(|&centre| (target.x..=target.x + target.width).contains(&centre))
                    .all(|centre| (x..=x + self.target.width).contains(&centre))
            })
    }
}

impl HistorySmoothingVideoProcessor {
    pub fn new() -> Self {
        Self::default()
    }

    fn count_detection(&mut self, frame: &mut FrameData, threshold: f32) {
        let CropResult::Single(target) = &frame.crop else {
            self.candidate = None;
            return;
        };
        if frame.object_count == 0 {
            return;
        }
        let frames = &mut self.history;
        let first_crop = frames.front().map(|first| &first.crop);
        let anchor = self
            .confirmed
            .as_ref()
            .or_else(|| match self.camera.as_ref().or(first_crop) {
                Some(CropResult::Single(area)) => Some(area),
                _ => None,
            })
            .cloned();
        let supported = self.candidate.take().filter(|(_, candidate)| {
            anchor
                .as_ref()
                .is_some_and(|anchor| (target.x - candidate.x).abs() < (target.x - anchor.x).abs())
        });
        if let Some((index, candidate)) = supported {
            if let Some(queued) = index
                .checked_sub(self.emitted)
                .and_then(|i| frames.get_mut(i))
            {
                queued.counted = Some(candidate.clone());
            }
            self.confirmed = Some(candidate);
        }
        let anchor = self.confirmed.as_ref().or(anchor.as_ref());
        if anchor.is_none_or(|anchor| {
            target.is_within_percentage(anchor, frame.image.width() as f32, threshold)
        }) {
            frame.counted = Some(target.clone());
            self.confirmed = Some(target.clone());
        } else {
            self.candidate = Some((self.emitted + frames.len(), target.clone()));
        }
    }

    fn start_pan(&self, camera: &CropArea, timing: SmoothingTiming, threshold: f32) -> Option<Pan> {
        let frames = &self.history;
        let lost = frames[0].object_count == 0;
        let single_run = || {
            frames.iter().enumerate().take_while(|(_, frame)| {
                matches!(frame.crop, CropResult::Single(_)) && (frame.object_count == 0) == lost
            })
        };
        let candidates =
            || single_run().filter_map(|(i, frame)| Some((i + 1, frame.counted.as_ref()?)));
        let (last_interval, last) = candidates().last().or_else(|| {
            if self.travelling {
                self.last_emitted_target.as_ref().map(|target| (1, target))
            } else {
                None
            }
        })?;
        if last.x == camera.x
            || (!self.travelling
                && last.is_within_percentage(camera, frames[0].image.width() as f32, threshold))
        {
            return None;
        }
        let minimum = (timing.frame_rate * MINIMUM_PAN_SECONDS).ceil() as usize;
        // A nearer endpoint can follow a fast crossing that stops inside the window.
        let endpoints: Vec<_> = candidates().collect();
        endpoints
            .into_iter()
            .rev()
            .filter(|(_, target)| (target.x - camera.x).signum() == (last.x - camera.x).signum())
            .map(|(interval, target)| Pan {
                start: camera.x,
                target: target.clone(),
                intervals: interval.max(minimum),
                elapsed: 0,
            })
            .find(|pan| pan.contains(single_run().take(pan.intervals)))
            .or_else(|| {
                // A subject can return outside the crop. Use the available time to get there.
                Some(Pan {
                    start: camera.x,
                    target: last.clone(),
                    intervals: last_interval.max(single_run().count()).max(minimum),
                    elapsed: 0,
                })
            })
    }

    fn next_crop(&mut self, timing: SmoothingTiming, threshold: f32) -> CropResult {
        let frames = &self.history;
        let frame = &frames[0];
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
            return target;
        };
        if let (CropResult::Single(area), CropResult::Single(_)) = (camera, &target) {
            if self.pan.is_none() {
                self.pan = self.start_pan(area, timing, threshold);
            }
            if let Some(pan) = &mut self.pan {
                self.travelling = true;
                pan.elapsed += 1;
                let mut area = pan.target.clone();
                area.x = pan.x_at(pan.elapsed);
                if pan.elapsed == pan.intervals {
                    self.pan = None;
                }
                return CropResult::Single(area);
            }
            self.travelling = false;
            return camera.clone();
        }

        let selected = select_layout(frames, camera, self.camera_count, timing.window, threshold);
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

    fn emit(&mut self, args: &Args, viewer: &mut VideoSink, timing: SmoothingTiming) -> Result<()> {
        let crop = self.next_crop(timing, args.smooth_percentage);
        let frame = self.history.pop_front().unwrap();
        video_processor_utils::debug_println(format_args!(
            "emitted_crop: {:?}, target: {:?}, centres: {:?}",
            crop, frame.crop, frame.centres
        ));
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

const MINIMUM_PAN_SECONDS: f64 = 0.25;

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
    fn process_frame_with_smoothing(
        &mut self,
        img: &usls::Image,
        latest_crop: &CropResult,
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
        self.timing = Some(timing);
        let mut frame = FrameData {
            crop: latest_crop.clone(),
            image: img.clone(),
            object_count: objects.len(),
            centres: objects.iter().map(|object| object.cx()).collect(),
            counted: None,
        };
        self.count_detection(&mut frame, args.smooth_percentage);
        self.history.push_back(frame);
        if self.history.len() > timing.window {
            self.emit(args, viewer, timing)?;
        }
        Ok(())
    }

    fn finalize_processing(&mut self, args: &Args, viewer: &mut VideoSink) -> Result<()> {
        if let Some(timing) = self.timing {
            while !self.history.is_empty() {
                self.emit(args, viewer, timing)?;
            }
        }
        Ok(())
    }
}
