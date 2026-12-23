use usls::Hbb;

pub(super) struct BodySupport {
    centre: (f32, f32),
    face: Hbb,
    reference: Hbb,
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
            reference: body.clone(),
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

fn towards(centre: f32, first: f32, second: f32) -> f32 {
    centre.clamp(first.min(second), first.max(second))
}
