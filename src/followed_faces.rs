use crate::cli::Args;
use crate::video_processor_utils::extract_objects_above_threshold;
use usls::{Hbb, Y};
use video_rs::ffmpeg::Rational;

pub(crate) fn continuation_limit(args: &Args) -> Option<f32> {
    (args.object == "face" && !args.no_follow).then_some((args.object_prob_threshold * 2.) / 3.)
}

struct Track {
    last: Hbb,
    pts: i64,
    previous: Option<(Hbb, i64)>,
}

impl Track {
    fn expected_center(&self, pts: i64) -> (f32, f32) {
        // The source time base cancels in the ratio of elapsed intervals.
        let (mut x, mut y) = (self.last.cx(), self.last.cy());
        if let Some((previous, time)) = &self.previous {
            let intervals = (pts - self.pts) as f64 / (self.pts - time) as f64;
            x += ((x - previous.cx()) as f64 * intervals) as f32;
            y += ((y - previous.cy()) as f64 * intervals) as f32;
        }
        (x, y)
    }

    fn distance(&self, observed: &Hbb, pts: i64) -> Option<f32> {
        let width = self.last.width().max(observed.width());
        let height = self.last.height().max(observed.height());
        if width > 2. * self.last.width().min(observed.width())
            || height > 2. * self.last.height().min(observed.height())
        {
            return None;
        }

        let (x, y) = self.expected_center(pts);
        let dx = (observed.cx() - x) / width;
        let dy = (observed.cy() - y) / height;
        let distance = dx * dx + dy * dy;
        (distance <= 1.).then_some(distance)
    }
}

pub(crate) struct FollowedFaces {
    tracks: Vec<Option<Track>>,
    previous_pts: Option<i64>,
    gap_ticks: i64,
}

impl FollowedFaces {
    pub(crate) fn new(time_base: Rational) -> Self {
        Self {
            tracks: Vec::new(),
            previous_pts: None,
            // Round down to the last tick at or before a quarter second.
            gap_ticks: i64::from(time_base.denominator()) / (4 * i64::from(time_base.numerator())),
        }
    }

    pub(crate) fn select(&mut self, detection: &Y, args: &Args, pts: i64, cut: bool) -> Vec<Hbb> {
        let Some(limit) = continuation_limit(args) else {
            return extract_objects_above_threshold(
                detection,
                &args.object,
                args.object_prob_threshold,
            )
            .into_iter()
            .cloned()
            .collect();
        };

        if cut {
            self.tracks.clear();
        }
        self.tracks.retain(|track| {
            track.as_ref().is_some_and(|track| {
                Some(track.pts) == self.previous_pts || pts - track.pts <= self.gap_ticks
            })
        });
        self.previous_pts = Some(pts);

        let candidates: Vec<_> = extract_objects_above_threshold(detection, &args.object, limit);
        let mut matches = Vec::new();
        let mut admitted: Vec<_> = candidates
            .iter()
            .map(|face| {
                face.confidence()
                    .is_some_and(|score| score >= args.object_prob_threshold)
            })
            .collect();
        for (index, face) in candidates.iter().enumerate() {
            for (id, track) in self.tracks.iter().flatten().enumerate() {
                if let Some(distance) = track.distance(face, pts) {
                    // A strong observation gets first claim even when a faint
                    // box is closer. Otherwise both could count as subjects.
                    matches.push((!admitted[index], distance, index, id));
                }
            }
        }
        matches.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.total_cmp(&b.1))
                .then(a.2.cmp(&b.2))
                .then(a.3.cmp(&b.3))
        });

        let mut previous: Vec<_> = (0..candidates.len()).map(|_| None).collect();
        for (_, _, index, id) in matches {
            if previous[index].is_none()
                && let Some(track) = self.tracks[id].take()
            {
                previous[index] = Some((track.last, track.pts));
                admitted[index] = true;
            }
        }

        self.tracks.retain(Option::is_some);
        let mut objects = Vec::new();
        for ((face, admitted), previous) in candidates.into_iter().zip(admitted).zip(previous) {
            if admitted {
                self.tracks.push(Some(Track {
                    last: face.clone(),
                    pts,
                    previous,
                }));
                objects.push(face.clone());
            }
        }
        objects
    }
}
