use crate::cli::Args;
use crate::video_processor_utils::extract_objects_above_threshold;
use anyhow::Result;
use usls::{Hbb, Y};
use video_rs::ffmpeg::Rational;

mod body;
mod standout;

use body::{BodySupport, containing, contains, unique};
use standout::Standout;

pub(crate) fn enabled(args: &Args) -> bool {
    args.object == "face" && !args.no_follow
}

pub(crate) fn continuation_limit(args: &Args) -> Option<f32> {
    enabled(args).then_some((args.object_prob_threshold * 2.) / 3.)
}

pub(crate) fn started_from_behind(object: &Hbb, args: &Args) -> bool {
    // Head and body support preserve the name of the observation that started the track.
    args.object == "face" && object.name() == Some("head")
}

struct Track {
    last: Hbb,
    pts: i64,
    previous: Option<(Hbb, i64)>,
    head: Option<HeadSupport>,
    body: Option<BodySupport>,
    on_body: bool,
}

struct HeadSupport {
    observed: Hbb,
    offset: (f32, f32),
    size: (f32, f32),
}

fn comparable_size(a: &Hbb, b: &Hbb) -> bool {
    a.width().max(b.width()) <= 2. * a.width().min(b.width())
        && a.height().max(b.height()) <= 2. * a.height().min(b.height())
}

fn head_distance(head: &Hbb, (x, y): (f32, f32)) -> Option<f32> {
    let dx = (x - head.cx()) / head.width();
    let dy = (y - head.cy()) / head.height();
    (dx.abs() <= 0.5 && dy.abs() <= 0.5).then_some(dx * dx + dy * dy)
}

impl Track {
    fn observe(last: Hbb, pts: i64, previous: Option<Track>, head: Option<HeadSupport>) -> Self {
        Self {
            last,
            pts,
            previous: previous.map(|track| (track.last, track.pts)),
            head,
            body: None,
            on_body: false,
        }
    }

    fn with_head(mut self, observed: Hbb, pts: i64) -> Self {
        let (offset, size) = if let Some(support) = self.head.take() {
            (support.offset, support.size)
        } else {
            let (x, y) = if self.on_body {
                // Move only as far as the head requires. Jumping to its centre
                // would read as speed and project the subject across the frame.
                (
                    self.last.cx().clamp(observed.xmin(), observed.xmax()),
                    self.last.cy().clamp(observed.ymin(), observed.ymax()),
                )
            } else {
                self.expected_center(pts)
            };
            (
                (
                    (x - observed.cx()) / observed.width(),
                    (y - observed.cy()) / observed.height(),
                ),
                (
                    self.last.width() / observed.width(),
                    self.last.height() / observed.height(),
                ),
            )
        };
        // Preserve the track's relative geometry so layout size rules and face
        // reacquisition use the same box, even as the head changes scale.
        let last = self.last.clone().with_cxcywh(
            observed.cx() + offset.0 * observed.width(),
            observed.cy() + offset.1 * observed.height(),
            size.0 * observed.width(),
            size.1 * observed.height(),
        );
        Self::observe(
            last,
            pts,
            Some(self),
            Some(HeadSupport {
                observed,
                offset,
                size,
            }),
        )
    }

    fn with_body(mut self, mut support: BodySupport, body: &Hbb, pts: i64) -> Self {
        let last = support.advance(body);
        let head = self.head.take();
        let mut track = Self::observe(last, pts, Some(self), head);
        track.body = Some(support);
        track.on_body = true;
        track
    }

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
        if !comparable_size(&self.last, observed) {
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
    face_seen: bool,
    standout: Standout,
}

impl FollowedFaces {
    pub(crate) fn new(time_base: Rational) -> Self {
        Self {
            tracks: Vec::new(),
            previous_pts: None,
            face_seen: false,
            standout: Standout::new(time_base),
            // Round down to the last tick at or before a quarter second.
            gap_ticks: i64::from(time_base.denominator()) / (4 * i64::from(time_base.numerator())),
        }
    }

    pub(crate) fn select(
        &mut self,
        detection: &Y,
        args: &Args,
        pts: i64,
        cut: bool,
        joint: Option<impl FnOnce() -> Result<Vec<Hbb>>>,
    ) -> Result<Vec<Hbb>> {
        let Some(limit) = continuation_limit(args) else {
            return Ok(extract_objects_above_threshold(
                detection,
                &args.object,
                args.object_prob_threshold,
            )
            .into_iter()
            .cloned()
            .collect());
        };

        if cut {
            self.tracks.clear();
            self.face_seen = false;
            self.standout.clear();
        }
        self.tracks.retain(|track| {
            track.as_ref().is_some_and(|track| {
                Some(track.pts) == self.previous_pts || pts - track.pts <= self.gap_ticks
            })
        });
        let previous_pts = self.previous_pts.replace(pts);

        let threshold = if self.face_seen {
            limit
        } else {
            args.object_prob_threshold
        };
        let candidates = extract_objects_above_threshold(detection, &args.object, threshold);
        if !self.face_seen && !candidates.is_empty() {
            self.face_seen = true;
            self.tracks.clear();
        }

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
        sort_matches(&mut matches);

        let mut previous: Vec<_> = (0..candidates.len()).map(|_| None).collect();
        for (_, _, index, id) in matches {
            if previous[index].is_none()
                && let Some(track) = self.tracks[id].take()
            {
                previous[index] = Some(track);
                admitted[index] = true;
            }
        }

        let faces: Vec<_> = candidates
            .into_iter()
            .zip(admitted)
            .zip(previous)
            .filter(|((_, admitted), _)| *admitted)
            .map(|((face, _), previous)| Track::observe(face.clone(), pts, previous, None))
            .collect();
        let mut objects: Vec<_> = faces.iter().map(|track| track.last.clone()).collect();
        if let Some(joint) = joint
            && (!self.face_seen || self.tracks.iter().any(Option::is_some))
        {
            let (heads, bodies): (Vec<_>, Vec<_>) = joint()?
                .into_iter()
                .filter(|b| matches!(b.name(), Some("head" | "body")))
                .partition(|b| b.name() == Some("head"));
            let heads = self.match_heads(heads, &bodies, &objects, pts);
            if !self.face_seen
                && self.tracks.is_empty()
                && let Some(head) = self.standout.observe(&heads, &bodies, pts)
            {
                let support = HeadSupport {
                    observed: head.clone(),
                    offset: (0., 0.),
                    size: (1., 1.),
                };
                self.tracks.push(Some(Track::observe(head, pts, None, Some(support))));
            }
            self.match_bodies(&bodies, &heads, &objects, pts, previous_pts);
            objects.extend(
                self.tracks
                    .iter()
                    .flatten()
                    .filter(|track| track.pts == pts)
                    .map(|track| track.last.clone()),
            );
        }
        self.tracks.retain(Option::is_some);
        self.tracks.extend(faces.into_iter().map(Some));
        Ok(objects)
    }

    fn match_heads(
        &mut self,
        heads: Vec<Hbb>,
        bodies: &[Hbb],
        faces: &[Hbb],
        pts: i64,
    ) -> Vec<Hbb> {
        let mut matches = Vec::new();
        for (index, head) in heads.iter().enumerate() {
            for (id, face) in faces.iter().enumerate() {
                if let Some(distance) = head_distance(head, (face.cx(), face.cy())) {
                    matches.push((false, distance, index, id));
                }
            }
            let belongs_to_body = bodies
                .iter()
                .any(|body| contains(body, (head.cx(), head.cy()), 0.));
            for (id, track) in self.tracks.iter().enumerate() {
                let Some(track) = track else { continue };
                if !(track.on_body && belongs_to_body)
                    && track
                        .head
                        .as_ref()
                        .is_none_or(|last| comparable_size(&last.observed, head))
                    && let Some(distance) = head_distance(head, track.expected_center(pts))
                {
                    matches.push((true, distance, index, id));
                }
            }
        }
        // A visible face has first claim on its own head. Each observation
        // can support only one subject, even if boxes overlap.
        sort_matches(&mut matches);
        let mut reserved = vec![false; faces.len()];
        let mut updated = vec![false; self.tracks.len()];
        let mut heads: Vec<_> = heads.into_iter().map(Some).collect();
        for (lost, _, index, id) in matches {
            if lost {
                if !updated[id]
                    && let Some(head) = heads[index].take()
                {
                    self.tracks[id] = self.tracks[id]
                        .take()
                        .map(|track| track.with_head(head, pts));
                    updated[id] = true;
                }
            } else if !reserved[id] && heads[index].take().is_some() {
                reserved[id] = true;
            }
        }
        heads.into_iter().flatten().collect()
    }

    fn match_bodies(
        &mut self,
        bodies: &[Hbb],
        heads: &[Hbb],
        faces: &[Hbb],
        pts: i64,
        previous_pts: Option<i64>,
    ) {
        let matched_heads: Vec<_> = self
            .tracks
            .iter()
            .map(|track| {
                track
                    .as_ref()
                    .filter(|track| track.pts == pts)
                    .and_then(|track| track.head.as_ref())
                    .map(|head| head.observed.clone())
            })
            .collect();
        let claims: Vec<_> = self
            .tracks
            .iter()
            .zip(&matched_heads)
            .map(|(track, head)| {
                let track = track.as_ref()?;
                if let Some(head) = head {
                    containing(bodies, (head.cx(), head.cy()), 0.)
                } else if Some(track.pts) != previous_pts {
                    None
                } else if let Some(support) = &track.body {
                    support.matching(bodies)
                } else {
                    containing(bodies, track.expected_center(pts), track.last.height())
                }
            })
            .collect();

        for (id, claim) in claims.iter().enumerate() {
            let Some(mut track) = self.tracks[id].take() else {
                continue;
            };
            let Some(index) = *claim else {
                track.body = None;
                track.on_body = false;
                self.tracks[id] = Some(track);
                continue;
            };
            let body = &bodies[index];
            // Even a face or head in several boxes reserves each of those boxes.
            let holds =
                |observation: &Hbb| contains(body, (observation.cx(), observation.cy()), 0.);
            let visible = faces.iter().filter(|face| holds(face)).collect::<Vec<_>>();
            let taken_by_head = matched_heads
                .iter()
                .enumerate()
                .any(|(other, head)| other != id && head.as_ref().is_some_and(holds));
            let contested = claims
                .iter()
                .enumerate()
                .any(|(other, &claim)| other != id && claim == Some(index));
            if track.on_body
                && !taken_by_head
                && !contested
                && let [face] = visible.as_slice()
                && containing(bodies, (face.cx(), face.cy()), 0.) == Some(index)
            {
                continue;
            }
            // A first claim rests on position alone, so a head that did not match
            // this track marks the body as someone else's.
            let shows_other_head =
                track.pts != pts && track.body.is_none() && heads.iter().any(holds);
            if taken_by_head || contested || shows_other_head || !visible.is_empty() {
                track.body = None;
                track.on_body = false;
            } else if track.pts == pts {
                track.body = Some(BodySupport::new(body, &track.last));
            } else if track.on_body
                && let Some(head) = unique(heads.iter().filter(|head| {
                    containing(bodies, (head.cx(), head.cy()), 0.) == Some(index)
                        && track
                            .head
                            .as_ref()
                            .is_none_or(|last| comparable_size(&last.observed, head))
                }))
            {
                track = track.with_head(head.clone(), pts);
                track.body = Some(BodySupport::new(body, &track.last));
            } else {
                let support = track
                    .body
                    .take()
                    .unwrap_or_else(|| BodySupport::new(body, &track.last));
                track = track.with_body(support, body, pts);
            }
            self.tracks[id] = Some(track);
        }
    }
}

fn sort_matches(matches: &mut [(bool, f32, usize, usize)]) {
    matches.sort_unstable_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(&b.3))
    });
}
