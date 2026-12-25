use crate::cli::Args;
use crate::crop::{self, CropArea, CropResult};
use anyhow::Result;
use std::collections::VecDeque;
use usls::{Hbb, Image};

pub struct FrameData {
    pub crop: CropResult,
    pub image: Image,
    pub object_count: usize,
    pub objects: Vec<Hbb>,
    pub counted: Option<CropArea>,
    pub starts_track: bool,
    pub small_second: bool,
    pub departure: Option<Departure>,
}

pub type CropHistory = VecDeque<FrameData>;

#[derive(Clone)]
pub(crate) struct Departure {
    pub start: usize,
    pub centre: CropResult,
}

#[derive(Clone)]
pub(crate) struct ResolvedTarget {
    pub crop: CropResult,
    pub detected: bool,
    pub supported: Vec<(usize, CropArea)>,
    pub starts_track: bool,
    pub small_second: bool,
    pub departure: Option<Departure>,
    pub cancelled_departure: Option<usize>,
    pub departure_confirmed: bool,
}

#[derive(Clone)]
struct Observation {
    frame: usize,
    crop: CropResult,
    centre: f32,
    edges: Option<(f32, f32)>,
}

impl Observation {
    fn new(frame: usize, crop: CropResult, objects: &[&Hbb], width: f32, height: f32) -> Self {
        let head = match &crop {
            CropResult::Single(area)
                if objects.len() == 1
                    || crop::calculate_bounding_box(objects).width > area.width =>
            {
                let mut matching = objects
                    .iter()
                    .filter(|head| crop::calculate_single_head_crop(width, height, head) == crop);
                matching.next().filter(|_| matching.next().is_none())
            }
            _ => None,
        };
        let edges = head.map(|head| (head.xmin(), head.xmax()));
        let centre = head.map_or_else(
            || match &crop {
                CropResult::Single(area) => area.x + area.width / 2.,
                _ => width / 2.,
            },
            |head| head.cx(),
        );
        Self {
            frame,
            crop,
            centre,
            edges,
        }
    }

    fn projected_centre(&self, track: &[Self]) -> f32 {
        let last = &track[track.len() - 1];
        let mut prediction = last.centre;
        if let [.., previous, last] = track {
            let speed = (last.centre - previous.centre) / (last.frame - previous.frame) as f32;
            prediction += speed * (self.frame - last.frame) as f32;
        }
        prediction
    }

    fn matches_position(&self, prediction: f32, tolerance: f32) -> bool {
        let box_width = self.edges.map_or(0., |(left, right)| right - left);
        (self.centre - prediction).abs() <= tolerance.max(box_width)
    }
}

#[derive(Default)]
pub(crate) struct ShotTarget {
    three_heads: crop::ThreeHeads,
    frame: usize,
    anchor: Option<CropResult>,
    track: Vec<Observation>,
    candidates: Vec<Vec<Observation>>,
    layout: Vec<Observation>,
    loss: Option<usize>,
    departure: Option<Departure>,
}

impl ShotTarget {
    pub(crate) fn resolve(
        &mut self,
        objects: &[&Hbb],
        is_graphic: bool,
        is_cut: bool,
        image: &Image,
        args: &Args,
        frame_rate: f64,
        history_window: usize,
    ) -> Result<ResolvedTarget> {
        if is_cut {
            *self = Self::default();
        }
        let frame = self.frame;
        self.frame += 1;
        let (width, height) = (image.width() as f32, image.height() as f32);
        let centre = crop::calculate_no_heads_crop(width, height, false);
        let mut calculated = if args.prioritize_text && is_graphic {
            crop::calculate_no_heads_crop(width, height, true)
        } else {
            crop::calculate_crop_for_shot(
                args.use_stack_crop,
                is_graphic,
                width,
                height,
                objects,
                &mut self.three_heads,
            )?
        };
        if args.use_stack_crop
            && crate::followed_faces::enabled(args)
            && let [left, right] = objects
            && let CropResult::Stacked(top, bottom) = &calculated
            && let Some(separated) = crop::separate_pair(top, bottom, [left, right], width, height)
        {
            calculated = separated;
        }
        let graphic = matches!(calculated, CropResult::Resize(_));
        let horizon = (frame_rate * 0.25).ceil() as usize;
        let absence = (frame_rate * 0.5).ceil() as usize;
        let mut result = ResolvedTarget {
            crop: calculated.clone(),
            detected: false,
            supported: Vec::new(),
            starts_track: false,
            small_second: false,
            departure: None,
            cancelled_departure: None,
            departure_confirmed: false,
        };
        let anchor = self.anchor.as_ref().unwrap_or(&centre);
        self.candidates
            .retain(|track| frame - track[0].frame <= horizon);
        let mut continuation = false;
        let accepted = if graphic || objects.is_empty() {
            self.layout.clear();
            None
        } else {
            let observation = Observation::new(frame, calculated.clone(), objects, width, height);
            let same_layout = !crop::crop_types_different(anchor, &calculated);
            let near = crop::is_crop_similar(anchor, &calculated, width, args.smooth_percentage);
            let tolerance = width * args.smooth_percentage / 100.;
            let mut follows_motion = false;
            if let Some(last) = self
                .track
                .last()
                .filter(|last| same_layout && frame - last.frame <= horizon)
            {
                let predicted = observation.projected_centre(&self.track);
                continuation = observation.matches_position(predicted, tolerance);
                let travel = predicted - last.centre;
                follows_motion = continuation
                    && travel.abs() > tolerance
                    && travel.signum() == (observation.centre - last.centre).signum();
            }
            if history_window == 0
                || frame == 0
                || (same_layout && near)
                || follows_motion
                || (same_layout && matches!(calculated, CropResult::Stacked(..)))
            {
                self.layout.clear();
                Some(vec![observation])
            } else if same_layout {
                self.layout.clear();
                self.confirm_far(observation, horizon, tolerance)
            } else {
                result.detected = true;
                self.confirm_layout(observation, history_window, width, args.smooth_percentage)
            }
        };

        if let Some(observations) = accepted {
            let first = observations[0].frame;
            result.starts_track = observations.len() > 1;
            if let Some(departure) = self.departure.take().filter(|d| first < d.start + absence) {
                result.cancelled_departure = Some(departure.start);
            }
            self.loss = None;
            self.candidates.clear();
            if !continuation {
                self.track.clear();
            }
            self.track.extend(observations.iter().cloned());
            self.track
                .retain(|observation| frame - observation.frame <= horizon);
            self.anchor = Some(calculated);
            result.detected = true;
            result.supported = observations
                .into_iter()
                .filter_map(|observation| match observation.crop {
                    CropResult::Single(area) => Some((observation.frame, area)),
                    _ => None,
                })
                .collect();
        } else if graphic && !objects.is_empty() {
            self.loss = None;
            self.candidates.clear();
        } else {
            let start = *self.loss.get_or_insert(frame);
            if self.departure.is_none()
                && frame - start >= absence
                && self.leaving(width, frame_rate)
            {
                result.departure_confirmed = true;
                self.departure = Some(Departure {
                    start,
                    centre: centre.clone(),
                });
                self.anchor = Some(centre.clone());
            }
        }
        result.departure = self.departure.clone();
        if !graphic && !result.detected {
            result.crop = self.anchor.as_ref().unwrap_or(&centre).clone();
        }
        Ok(result)
    }

    fn confirm_far(
        &mut self,
        observation: Observation,
        horizon: usize,
        tolerance: f32,
    ) -> Option<Vec<Observation>> {
        for track in &mut self.candidates {
            if !observation.matches_position(observation.projected_centre(track), tolerance) {
                continue;
            }
            track.push(observation.clone());
            let span = observation.frame - track[0].frame + 1;
            if span >= horizon && track.len() * 2 >= span {
                return Some(std::mem::take(track));
            }
        }
        self.candidates.push(vec![observation]);
        None
    }

    fn confirm_layout(
        &mut self,
        observation: Observation,
        window: usize,
        width: f32,
        threshold: f32,
    ) -> Option<Vec<Observation>> {
        if self.layout.last().is_some_and(|last| {
            !crop::is_crop_similar(&last.crop, &observation.crop, width, threshold)
        }) {
            self.layout.clear();
        }
        self.layout.push(observation);
        if self.layout.len() >= (window / 4).max(2) {
            Some(std::mem::take(&mut self.layout))
        } else {
            None
        }
    }

    fn leaving(&self, width: f32, rate: f64) -> bool {
        let Some(last) = self.track.last() else {
            return false;
        };
        let Some((left, right)) = last.edges else {
            return false;
        };
        let tolerance = width / 640.;
        if left <= tolerance || right >= width - tolerance {
            return true;
        }
        let first = &self.track[0];
        if first.edges.is_none() || first.frame == last.frame {
            return false;
        }
        let travel =
            (last.centre - first.centre) * (rate * 0.25) as f32 / (last.frame - first.frame) as f32;
        left + travel <= 0. || right + travel >= width
    }
}
