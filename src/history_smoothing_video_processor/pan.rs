use crate::cli::Args;
use crate::crop::{CropArea, CropResult};
use crate::followed_faces;
use crate::history::{CropHistory, FrameData};
use crate::video_processor::SmoothingTiming;

const MINIMUM_PAN_SECONDS: f64 = 0.25;

pub(super) struct Pan {
    start: f32,
    target: CropArea,
    intervals: usize,
    elapsed: usize,
}

impl Pan {
    pub(super) fn new(camera: &CropArea, target: &CropArea, intervals: usize) -> Self {
        Self {
            start: camera.x,
            target: target.clone(),
            intervals,
            elapsed: 0,
        }
    }

    fn advance(&mut self) -> (CropArea, bool) {
        self.elapsed += 1;
        let mut area = self.target.clone();
        area.x = self.x_at(self.elapsed);
        (area, self.elapsed == self.intervals)
    }

    fn x_at(&self, interval: usize) -> f32 {
        let fraction = interval.min(self.intervals) as f32 / self.intervals as f32;
        self.start + fraction * (self.target.x - self.start)
    }

    /// Counts frames where the pan leaves out a subject that the target crop shows.
    fn misses<'a>(
        &self,
        frames: impl Iterator<Item = (usize, &'a FrameData)>,
        target_at: impl Fn(usize) -> Option<&'a CropArea>,
    ) -> usize {
        frames
            .filter_map(|(i, frame)| Some((i, frame, target_at(i)?)))
            .filter(|(i, frame, target)| {
                let x = self.x_at(i + 1);
                frame
                    .objects
                    .iter()
                    .map(usls::Hbb::cx)
                    .filter(|centre| (target.x..=target.x + target.width).contains(centre))
                    .any(|centre| !(x..=x + self.target.width).contains(&centre))
            })
            .count()
    }
}

pub(super) fn step(pan: &mut Option<Pan>, travelling: &mut bool, camera: &CropArea) -> CropResult {
    *travelling = pan.is_some();
    let Some(active) = pan.as_mut() else {
        return CropResult::Single(camera.clone());
    };
    let (area, finished) = active.advance();
    if finished {
        *pan = None;
    }
    CropResult::Single(area)
}

pub(super) fn start_pan(
    camera: &CropArea,
    frames: &CropHistory,
    travelling: bool,
    last_emitted_target: Option<&CropArea>,
    timing: SmoothingTiming,
    args: &Args,
    picks: &[Option<(CropArea, &usls::Hbb)>],
) -> Option<Pan> {
    let threshold = args.smooth_percentage;
    let target_at = |i: usize| match picks.get(i) {
        Some(pick) => pick.as_ref().map(|(area, _)| area),
        None => frames[i].counted.as_ref(),
    };
    let single_run = || {
        frames.iter().enumerate().take_while(|(i, frame)| {
            let in_run = if picks.is_empty() {
                matches!(frame.crop, CropResult::Single(_))
            } else {
                *i < picks.len()
            };
            in_run
                && frame.departure.is_none()
                && (*i == 0 || !frame.starts_track)
        })
    };
    let candidates = || single_run().filter_map(|(i, _)| {
        target_at(0)?;
        Some((i + 1, target_at(i)?))
    });
    let (last_interval, last) = candidates().last().or_else(|| {
        if travelling {
            last_emitted_target.map(|target| (1, target))
        } else {
            None
        }
    })?;
    if last.x == camera.x
        || (!travelling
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
        .map(|(interval, target)| Pan::new(camera, target, interval.max(minimum)))
        .find(|pan| pan.misses(single_run().take(pan.intervals), target_at) == 0)
        .or_else(|| {
            let longest = last_interval.max(single_run().count()).max(minimum);
            let slowest = Pan::new(camera, last, longest);
            // A subject can return outside the crop. Use the available time to get there.
            // `--no-follow` promises 0.5.0 output, which panned this slowly every time.
            if !followed_faces::enabled(args) || slowest.misses(single_run().take(1), target_at) > 0 {
                return Some(slowest);
            }
            // The subject outruns every pan. Lose it for the fewest frames, as slowly
            // as that allows.
            (minimum..=longest)
                .rev()
                .map(|intervals| Pan::new(camera, last, intervals))
                .min_by_key(|pan| pan.misses(single_run(), target_at))
        })
}
