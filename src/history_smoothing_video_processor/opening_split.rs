use super::*;

impl HistorySmoothingVideoProcessor {
    pub(super) fn opening_single(
        &mut self,
        timing: SmoothingTiming,
        args: &Args,
    ) -> Option<CropResult> {
        let first = &self.history[0];
        if !args.use_stack_crop
            || !followed_faces::enabled(args)
            || args.min_split_duration == 0.
            || first.object_count != 2
            || !matches!(first.crop, CropResult::Stacked(..))
        {
            return None;
        }
        let horizon = (args.min_split_duration * timing.frame_rate).ceil() as usize;
        if let Some((area, settles)) = self.opening_pair(timing.window, horizon) {
            self.opening_pair_until = settles;
            return Some(CropResult::Single(area));
        }
        self.opening_larger_face(timing.window, horizon, args.smooth_percentage)
    }

    fn opening_pair(&self, window: usize, horizon: usize) -> Option<(CropArea, usize)> {
        let first = &self.history[0];
        let bounds = crop::calculate_bounding_box(&[&first.objects[0], &first.objects[1]]);
        let held = crop::centre_on_pair(
            &bounds,
            first.image.width() as f32,
            first.image.height() as f32,
        );
        // The renderer truncates the crop edges to source pixels.
        let left = held.x.floor();
        let right = left + held.width.floor();
        let mut run = 0;
        let mut last_clipped = None;
        let frames = self
            .history
            .iter()
            .chain(self.waiting.iter().map(|(frame, _)| frame));
        for (index, frame) in frames.take(horizon).enumerate() {
            // A graphic counts no objects.
            if frame.object_count != 2 {
                return None;
            }
            let [a, b] = frame.objects.as_slice() else {
                return None;
            };
            let bounds = crop::calculate_bounding_box(&[a, b]);
            // Two faces can also get a single crop that shows only the larger one.
            let fits = bounds.width <= held.width;
            run = if fits { run + 1 } else { 0 };
            let start = index + 1 - run;
            // Clipping during a fitting run only matters if that run breaks.
            if last_clipped.is_some_and(|clipped| clipped < start) {
                return None;
            }
            let quarter = a.width().min(b.width()) / 4.;
            if left - bounds.x > quarter
                || bounds.x + bounds.width - right > quarter
                || [a, b].iter().any(|face| {
                    let visible = face.xmax().min(right) - face.xmin().max(left);
                    visible < face.width() * 0.75
                })
            {
                last_clipped = Some(index);
            }
            if run > window {
                return Some((held, start));
            }
        }
        let queued = self.history.len() + self.waiting.len();
        (queued <= horizon && run >= (window / 4).max(2)).then_some((held, queued - run))
    }

    fn opening_larger_face(
        &self,
        window: usize,
        horizon: usize,
        threshold: f32,
    ) -> Option<CropResult> {
        let first = &self.history[0];
        let width = first.image.width() as f32;
        let frames = self
            .history
            .iter()
            .chain(self.waiting.iter().map(|(frame, _)| frame));
        // A small run still going where the scan stops may be a dip the split would survive.
        let mut undecided = self.history.len() + self.waiting.len() >= horizon;
        let mut previous = None;
        let mut run = 0;
        for frame in frames.take(horizon).skip(1) {
            if frame.small_second {
                let similar = previous
                    .is_some_and(|crop| crop::is_crop_similar(crop, &frame.crop, width, threshold));
                run = if similar { run + 1 } else { 1 };
                if run > window {
                    undecided = false;
                    break;
                }
                previous = Some(&frame.crop);
            } else if frame.object_count == 2 && matches!(frame.crop, CropResult::Stacked(..)) {
                // Layout selection holds a split that returns within the window.
                run = 0;
            } else {
                undecided = false;
                break;
            }
        }
        if undecided || run < (window / 4).max(2) {
            return None;
        }
        let heads = [&first.objects[0], &first.objects[1]];
        Some(crop::calculate_crop_from_largest_head(
            width,
            first.image.height() as f32,
            &heads,
        ))
    }
}
