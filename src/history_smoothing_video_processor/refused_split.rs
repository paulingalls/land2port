use crate::crop::{self, CropArea, CropResult};
use crate::history::FrameData;
use usls::Hbb;

pub(super) fn shows_face(camera: &CropArea, face: &Hbb) -> bool {
    face.xmin().max(camera.x) < face.xmax().min(camera.x + camera.width)
}

pub(super) fn continuation<'a>(
    mut frames: impl Iterator<Item = &'a FrameData>,
    last_target: &CropArea,
) -> (Vec<Option<(CropArea, &'a Hbb)>>, Option<&'a CropArea>) {
    let mut run = Vec::new();
    let mut next_single = None;
    for frame in &mut frames {
        match &frame.crop {
            CropResult::Stacked(..) => run.push(frame),
            CropResult::Single(area) => {
                next_single = Some(area);
                break;
            }
            CropResult::Resize(_) => break,
        }
    }

    let mut reference = next_single.unwrap_or(last_target).x;
    let mut pick = |frame| {
        let choice = nearest_face(frame, reference);
        if let Some((area, _)) = &choice {
            reference = area.x;
        }
        choice
    };
    let picks = if next_single.is_some() {
        let mut picks: Vec<_> = run.into_iter().rev().map(&mut pick).collect();
        picks.reverse();
        picks
    } else {
        run.into_iter().map(pick).collect()
    };
    (picks, next_single)
}

fn nearest_face(frame: &FrameData, reference_x: f32) -> Option<(CropArea, &Hbb)> {
    let largest = frame.objects.iter().map(Hbb::area).fold(0., f32::max);
    let width = frame.image.width() as f32;
    let height = frame.image.height() as f32;
    frame.objects.iter()
        .filter(|face| face.area() >= largest * (2. / 3.))
        .map(|face| {
            let CropResult::Single(area) = crop::calculate_single_head_crop(width, height, face) else {
                unreachable!("one face must produce a single crop");
            };
            (area, face)
        })
        .min_by(|(a, _), (b, _)| (a.x - reference_x).abs().total_cmp(&(b.x - reference_x).abs()))
}
