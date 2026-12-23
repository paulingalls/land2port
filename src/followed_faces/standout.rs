use super::{comparable_size, contains, head_distance};
use usls::Hbb;
use video_rs::ffmpeg::Rational;

const DOMINANCE: f32 = 4.;

pub(super) struct Standout {
    candidate: Option<Candidate>,
    pub(super) confirmation_ticks: i64,
}

struct Candidate {
    head: Hbb,
    since: i64,
}

impl Standout {
    pub(super) fn new(time_base: Rational) -> Self {
        let quarter = 4 * i64::from(time_base.numerator());
        let denominator = i64::from(time_base.denominator());
        Self {
            candidate: None,
            confirmation_ticks: (denominator + quarter - 1) / quarter,
        }
    }

    pub(super) fn clear(&mut self) {
        self.candidate = None;
    }

    pub(super) fn observe(&mut self, heads: &[Hbb], bodies: &[Hbb], pts: i64) -> Option<Hbb> {
        let previous = self.candidate.take();
        let head = standout_head(heads, bodies)?;
        let since = previous
            .filter(|last| {
                comparable_size(head, &last.head)
                    && head_distance(head, (last.head.cx(), last.head.cy())).is_some()
            })
            .map_or(pts, |last| last.since);
        if pts - since >= self.confirmation_ticks {
            return Some(head.clone());
        }
        self.candidate = Some(Candidate {
            head: head.clone(),
            since,
        });
        None
    }
}

fn standout_head<'a>(heads: &'a [Hbb], bodies: &[Hbb]) -> Option<&'a Hbb> {
    let head = heads.iter().max_by(|a, b| a.area().total_cmp(&b.area()))?;
    if heads
        .iter()
        .any(|other| !std::ptr::eq(head, other) && head.area() < DOMINANCE * other.area())
    {
        return None;
    }

    let holds = |body: &Hbb, head: &Hbb| contains(body, (head.cx(), head.cy()), 0.);
    let body = bodies
        .iter()
        .filter(|body| holds(body, head))
        .max_by(|a, b| a.area().total_cmp(&b.area()))?;
    if head.area() * 2. >= body.area() {
        return None;
    }
    if bodies.iter().any(|other| {
        body.area() < DOMINANCE * other.area() && !heads.iter().any(|head| holds(other, head))
    }) {
        return None;
    }
    Some(head)
}
