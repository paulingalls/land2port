use super::{FollowedFaces, comparable_size};
use usls::Hbb;

pub(super) struct BodySupport {
    centre: (f32, f32),
    face: Hbb,
    reference: Hbb,
    last: Hbb,
    carrying_track: bool,
}

pub(super) fn contains(body: &Hbb, (x, y): (f32, f32), above: f32) -> bool {
    x >= body.xmin() && x <= body.xmax() && y >= body.ymin() - above && y <= body.ymax()
}

fn containing(bodies: &[Hbb], centre: (f32, f32), above: f32) -> Option<usize> {
    unique(
        bodies
            .iter()
            .enumerate()
            .filter_map(|(index, body)| contains(body, centre, above).then_some(index)),
    )
}

fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

impl BodySupport {
    pub(super) fn new(body: &Hbb, face: &Hbb) -> Self {
        Self {
            centre: (face.cx(), face.cy()),
            face: face.clone(),
            reference: body.clone(),
            last: body.clone(),
            carrying_track: false,
        }
    }

    pub(super) fn matching(&self, bodies: &[Hbb]) -> Option<usize> {
        let (index, overlap) = unique(bodies.iter().enumerate().filter_map(|(index, body)| {
            let overlap = self.last.iou(body);
            (overlap >= 0.25).then_some((index, overlap))
        }))?;
        (overlap >= 0.5).then_some(index)
    }

    pub(super) fn is_carrying_track(&self) -> bool {
        self.carrying_track
    }

    pub(super) fn advance(&mut self, body: &Hbb) -> Hbb {
        self.carrying_track = true;
        // Each edge places the face where it stood at the reference. Move only
        // when both places lie to one side: a limb shifts one edge, and summing
        // per-frame travel would lose motion whenever the edges take turns.
        let (face, from) = (&self.face, &self.reference);
        self.centre.0 = towards(
            self.centre.0,
            face.cx() + body.xmin() - from.xmin(),
            face.cx() + body.xmax() - from.xmax(),
        );
        self.centre.1 = towards(
            self.centre.1,
            face.cy() + body.ymin() - from.ymin(),
            face.cy() + body.ymax() - from.ymax(),
        );
        self.last = body.clone();
        self.face.clone().with_cxcywh(
            self.centre.0.clamp(body.xmin(), body.xmax()),
            self.centre.1,
            self.face.width(),
            self.face.height(),
        )
    }
}

impl FollowedFaces {
    pub(super) fn match_bodies(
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
                let track = track.as_ref().filter(|track| track.established)?;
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
            if track.on_body()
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
            } else if track.pts == pts {
                track.body = Some(BodySupport::new(body, &track.last));
            } else if track.on_body()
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

fn towards(centre: f32, first: f32, second: f32) -> f32 {
    centre.clamp(first.min(second), first.max(second))
}
