use super::*;

impl HistorySmoothingVideoProcessor {
    pub(super) fn opening_single(&self, timing: SmoothingTiming, args: &Args) -> Option<CropResult> {
        let first = &self.history[0];
        if args.min_split_duration == 0. || first.object_count != 2
            || !matches!(first.crop, CropResult::Stacked(..))
        {
            return None;
        }
        let width = first.image.width() as f32;
        let horizon = (args.min_split_duration * timing.frame_rate).ceil() as usize;
        let frames = self.history.iter().chain(self.waiting.iter().map(|(frame, _)| frame));
        // A small run still going where the scan stops may be a dip the split would survive.
        let mut undecided = self.history.len() + self.waiting.len() >= horizon;
        let mut previous = None;
        let mut run = 0;
        for frame in frames.take(horizon).skip(1) {
            if frame.small_second {
                let similar = previous.is_some_and(|crop| {
                    crop::is_crop_similar(crop, &frame.crop, width, args.smooth_percentage)
                });
                run = if similar { run + 1 } else { 1 };
                if run > timing.window {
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
        if undecided || run < (timing.window / 4).max(2) {
            return None;
        }
        let heads = [&first.objects[0], &first.objects[1]];
        Some(crop::calculate_crop_from_largest_head(width, first.image.height() as f32, &heads))
    }
}
