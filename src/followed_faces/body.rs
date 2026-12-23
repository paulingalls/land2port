use usls::Hbb;

pub(super) struct BodySupport {
    centre: (f32, f32),
    face: Hbb,
    last: Hbb,
}

pub(super) fn contains(body: &Hbb, (x, y): (f32, f32), above: f32) -> bool {
    x >= body.xmin() && x <= body.xmax() && y >= body.ymin() - above && y <= body.ymax()
}

pub(super) fn containing(bodies: &[Hbb], centre: (f32, f32), above: f32) -> Option<usize> {
    unique(
        bodies
            .iter()
            .enumerate()
            .filter_map(|(index, body)| contains(body, centre, above).then_some(index)),
    )
}

pub(super) fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

impl BodySupport {
    pub(super) fn new(body: &Hbb, face: &Hbb) -> Self {
        Self {
            centre: (face.cx(), face.cy()),
            face: face.clone(),
            last: body.clone(),
        }
    }

    pub(super) fn matching(&self, bodies: &[Hbb]) -> Option<usize> {
        let (index, overlap) = unique(bodies.iter().enumerate().filter_map(|(index, body)| {
            let overlap = self.last.iou(body);
            (overlap >= 0.25).then_some((index, overlap))
        }))?;
        (overlap >= 0.5).then_some(index)
    }

    pub(super) fn advance(&mut self, body: &Hbb) -> Hbb {
        // Measure successive boxes so a limb extended after a move cannot undo it.
        self.centre.0 += shared_travel(
            body.xmin() - self.last.xmin(),
            body.xmax() - self.last.xmax(),
        );
        self.centre.1 += shared_travel(
            body.ymin() - self.last.ymin(),
            body.ymax() - self.last.ymax(),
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

fn shared_travel(first: f32, second: f32) -> f32 {
    if first.is_sign_positive() == second.is_sign_positive() {
        first.signum() * first.abs().min(second.abs())
    } else {
        0.
    }
}
