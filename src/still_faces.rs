use crate::cli::Args;
use image::{Rgb, RgbImage};
use usls::{Hbb, Image, Y};

pub(crate) const MAX_OPENING_BYTES: usize = 384 * 1024 * 1024;
const MIN_BOX_IOU: f32 = 0.88;
const MAX_MEAN_CHANNEL_CHANGE: u32 = 3;
const GRID: usize = 12;
type Samples = [Rgb<u8>; GRID * GRID];

struct Track {
    id: usize,
    anchor: Hbb,
    pixels: Samples,
    elapsed: usize,
    confirmed: bool,
}

// Sample the original box in frame coordinates. Resampling a slightly
// jittering detection would make even a printed face look like it moved.
fn sample(image: &RgbImage, face: &Hbb) -> Samples {
    std::array::from_fn(|i| {
        let x = face.xmin() + (i % GRID) as f32 * face.width() / GRID as f32;
        let y = face.ymin() + (i / GRID) as f32 * face.height() / GRID as f32;
        *image.get_pixel(
            (x as u32).min(image.width() - 1),
            (y as u32).min(image.height() - 1),
        )
    })
}

impl Track {
    fn unchanged(&self, image: &RgbImage) -> bool {
        let current = sample(image, &self.anchor);
        let difference: u32 = self
            .pixels
            .iter()
            .zip(current)
            .flat_map(|(a, b)| a.0.into_iter().zip(b.0))
            .map(|(a, b)| a.abs_diff(b) as u32)
            .sum();
        // Allow small codec variations on the 0–255 RGB scale.
        difference <= MAX_MEAN_CHANNEL_CHANGE * (3 * current.len()) as u32
    }
}

pub struct DetectedFrame {
    pub image: Image,
    pub detection: Y,
    pub objects: Vec<Hbb>,
    pub is_cut: bool,
}

pub struct StillFaces {
    next_id: usize,
    opening: bool,
    pending: Vec<(DetectedFrame, Vec<usize>)>,
    tracks: Vec<Track>,
    window: usize,
}

impl StillFaces {
    pub fn new(fps: f64) -> Self {
        Self {
            next_id: 0,
            opening: true,
            pending: Vec::new(),
            tracks: Vec::new(),
            window: (2. * fps).round().max(1.) as usize,
        }
    }

    // Hold the start of a multi-face shot only while at least one original
    // detection is still a candidate. A cut or EOF releases short shots intact.
    pub fn push(&mut self, mut frame: DetectedFrame, args: &Args) -> Vec<DetectedFrame> {
        let mut ready = Vec::new();
        if frame.is_cut {
            ready = self.finish();
            self.opening = true;
        }
        self.track(&frame.image.image, &frame.objects, frame.is_cut);
        let age = self.pending.len();
        let moved = self.tracks.iter().any(|t| t.elapsed < age);
        let candidates = frame.poster_candidates(args, age == 0 || moved);
        if self.opening {
            self.opening = args.use_stack_crop
                && age < self.window
                && candidates.iter().any(|&i| self.tracks[i].elapsed == age)
                && self.fits_opening(&frame);
            if self.opening {
                self.pending
                    .push((frame, self.tracks.iter().map(|t| t.id).collect()));
                return ready;
            }
        }

        let mut stationary = Vec::new();
        if self.tracks.iter().any(|t| t.elapsed < self.window) {
            for i in candidates {
                let track = &mut self.tracks[i];
                // At the byte limit, only accept a shorter observation if the
                // candidate survived the whole opening and another face moved.
                if moved && track.elapsed == age {
                    track.confirmed = true;
                }
                if track.confirmed || track.elapsed >= self.window {
                    stationary.push(track.id);
                }
            }
        }
        for (mut earlier, ids) in self.pending.drain(..) {
            earlier.prefer_moving(&stationary, ids.into_iter());
            ready.push(earlier);
        }
        frame.prefer_moving(&stationary, self.tracks.iter().map(|t| t.id));
        ready.push(frame);
        ready
    }

    fn fits_opening(&self, frame: &DetectedFrame) -> bool {
        let held: usize = self
            .pending
            .iter()
            .map(|(f, _)| f.image.image.as_raw().len())
            .sum();
        held + frame.image.image.as_raw().len() <= MAX_OPENING_BYTES
    }

    pub fn finish(&mut self) -> Vec<DetectedFrame> {
        self.pending.drain(..).map(|(frame, _)| frame).collect()
    }

    fn track(&mut self, image: &RgbImage, faces: &[Hbb], cut: bool) {
        let mut previous = std::mem::take(&mut self.tracks);
        if cut {
            previous.clear();
        }

        // Consume matches once, independent of detection order. Compare to
        // the anchor, not the previous frame, so slow drift accumulates.
        for face in faces {
            let matched = previous
                .iter()
                .position(|t| t.anchor.iou(face) >= MIN_BOX_IOU);
            let track = match matched.map(|i| previous.swap_remove(i)) {
                Some(mut track) if track.unchanged(image) => {
                    track.elapsed += 1;
                    track
                }
                _ => {
                    self.next_id += 1;
                    Track {
                        id: self.next_id,
                        anchor: face.clone(),
                        pixels: sample(image, face),
                        elapsed: 0,
                        confirmed: false,
                    }
                }
            };
            self.tracks.push(track);
        }
    }
}

impl DetectedFrame {
    fn poster_candidates(&self, args: &Args, check_dominant: bool) -> Vec<usize> {
        let mut visible = self.crop_objects(args);
        visible.sort_unstable_by(|a, b| b.area().total_cmp(&a.area()));
        let Some(largest) = visible.first().map(|face| face.area()) else {
            return Vec::new();
        };
        let smallest = visible.last().unwrap().area();
        let mut candidates = Vec::new();
        for (i, face) in self.objects.iter().enumerate() {
            let area = face.area();
            if area < smallest {
                continue;
            }
            if visible.len() == 1 {
                // A dominant print can hide the moving speaker below the area
                // cutoff. Probe one frame before buffering that exception.
                if check_dominant
                    && self
                        .objects
                        .iter()
                        .any(|other| other.area() < largest * 0.25)
                {
                    candidates.push(i);
                }
            } else {
                // Stillness alone cannot distinguish a listener from a poster.
                // Protect peers, including the fourth face in a crowded shot.
                let extra = visible.get(3).is_some_and(|fourth| area < fourth.area());
                if area < largest * 0.25 || (extra && area < largest * 0.5) {
                    candidates.push(i);
                }
            }
        }
        candidates
    }

    fn prefer_moving(&mut self, stationary: &[usize], mut ids: impl Iterator<Item = usize>) {
        // Detection order can change between the opening and its replay.
        if !stationary.is_empty() && stationary.len() < self.objects.len() {
            self.objects
                .retain(|_| !stationary.contains(&ids.next().unwrap()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argh::FromArgs;
    use image::Rgb;

    fn stacked() -> Args {
        Args::from_args(&["land2port"], &["--use-stack-crop"]).unwrap()
    }

    fn with_poster(index: u8, is_cut: bool) -> DetectedFrame {
        pair(index, is_cut, Hbb::from_xywh(5., 5., 10., 15.))
    }

    fn two_faces(index: u8, is_cut: bool) -> DetectedFrame {
        pair(index, is_cut, Hbb::from_xyxy(5., 5., 30., 45.))
    }

    fn pair(index: u8, is_cut: bool, left: Hbb) -> DetectedFrame {
        let image = RgbImage::from_fn(
            100,
            50,
            |x, _| Rgb([if x < 40 { 0 } else { index * 20 }; 3]),
        );
        let mut objects = vec![left, Hbb::from_xyxy(45., 5., 80., 45.)];
        if index % 2 == 1 {
            objects.reverse();
        }
        DetectedFrame {
            image: Image::from(image),
            detection: Y::default(),
            objects,
            is_cut,
        }
    }

    #[test]
    fn a_listener_stays_in_the_pair_while_still_and_after_a_nod() {
        let mut tracker = StillFaces::new(2.);
        let mut seen = 0;
        for i in 0..12 {
            let mut frame = two_faces(i, false);
            if i == 6 {
                for x in 5..30 {
                    for y in 5..45 {
                        frame.image.image.put_pixel(x, y, Rgb([100; 3]));
                    }
                }
            }
            for ready in tracker.push(frame, &stacked()) {
                assert_eq!(ready.objects.len(), 2, "frame {seen}");
                seen += 1;
            }
        }
        assert_eq!(seen, 12);
    }

    #[test]
    fn four_participants_keep_a_still_listener_alongside_a_smaller_poster() {
        let mut tracker = StillFaces::new(2.);
        let mut seen = 0;
        for i in 0..8 {
            let mut frame = two_faces(i, false);
            frame.objects.extend([
                Hbb::from_xywh(4., 5., 16., 40.),  // listening
                Hbb::from_xywh(12., 5., 12., 35.), // poster
                Hbb::from_xywh(62., 5., 25., 40.),
            ]);
            for ready in tracker.push(frame, &stacked()) {
                assert_eq!(ready.objects.len(), 4);
                assert!(ready.objects.iter().all(|face| face.xmin() != 12.));
                seen += 1;
            }
        }
        assert_eq!(seen, 8);
    }

    #[test]
    fn hidden_detections_do_not_delay_a_visible_pair() {
        let mut tracker = StillFaces::new(30.);
        let mut frame = two_faces(0, false);
        frame.objects.push(Hbb::from_xywh(35., 5., 2., 3.));
        assert_eq!(tracker.push(frame, &stacked()).len(), 1);
    }

    #[test]
    fn a_tiny_static_detection_does_not_hold_a_moving_speakers_opening() {
        let mut tracker = StillFaces::new(30.);
        let mut seen = 0;
        for i in 0..4 {
            let frame = pair(i, i == 2, Hbb::from_xywh(5., 5., 3., 3.));
            seen += tracker.push(frame, &stacked()).len();
            if i % 2 == 1 {
                assert_eq!(seen, i as usize + 1);
            }
        }
    }

    #[test]
    fn high_rate_openings_bound_rgb_bytes_and_release_frames_in_order() {
        let mut tracker = StillFaces::new(240.);
        let mut seen = 0;
        for i in 0..24 {
            let mut frame = with_poster(i % 10, false);
            frame.image.image = RgbImage::new(3840, 2160);
            frame.image.image.put_pixel(0, 0, Rgb([i; 3]));
            for ready in tracker.push(frame, &stacked()) {
                assert_eq!(ready.image.image.get_pixel(0, 0)[0], seen);
                assert_eq!(ready.objects.len(), 2);
                seen += 1;
            }
            assert!(tracker.pending.len() * 3840 * 2160 * 3 <= 384 * 1024 * 1024);
        }
        assert_eq!(seen, 24);
    }

    #[test]
    fn a_frozen_shot_keeps_its_subjects_during_replay_and_live_processing() {
        for count in [1, 2] {
            let mut tracker = StillFaces::new(2.);
            let mut seen = 0;
            for _ in 0..8 {
                let mut frame = with_poster(0, false);
                frame.objects.truncate(count);
                for ready in tracker.push(frame, &stacked()) {
                    assert_eq!(ready.objects.len(), count);
                    seen += 1;
                }
            }
            assert_eq!(seen, 8);
        }
    }

    #[test]
    fn opening_tracks_follow_reordered_detections_back_to_frame_zero() {
        let mut filter = StillFaces::new(2.);
        let frames: Vec<_> = (0..6)
            .flat_map(|i| filter.push(with_poster(i, false), &stacked()))
            .collect();
        assert_eq!(frames.len(), 6);
        for (i, frame) in frames.iter().enumerate() {
            assert_eq!(frame.image.image.get_pixel(80, 0)[0], i as u8 * 20);
            assert_eq!(frame.objects.len(), 1);
            assert_eq!(frame.objects[0].xmin(), 45.);
        }
    }

    #[test]
    fn cut_and_eof_release_short_openings_without_removing_faces() {
        let mut filter = StillFaces::new(2.);
        let mut frames: Vec<_> = (0..6)
            .flat_map(|i| filter.push(with_poster(i, i == 3), &stacked()))
            .collect();
        assert_eq!(frames.len(), 3);
        frames.extend(filter.finish());
        assert_eq!(frames.len(), 6);
        assert!(frames[3].is_cut);
        assert!(frames.iter().all(|frame| frame.objects.len() == 2));
        let single = Args::from_args(&["land2port"], &[]).unwrap();
        assert_eq!(filter.push(with_poster(6, true), &single).len(), 1);
    }

    #[test]
    fn filters_only_stationary_faces_after_two_seconds_and_resets_on_cut() {
        let mut filter = StillFaces::new(3.);
        let single = Args::from_args(&["land2port"], &[]).unwrap();
        let poster = Hbb::from_xyxy(10., 10., 30., 20.);
        let jitter = Hbb::from_xyxy(11., 10., 31., 20.);
        let speaker = Hbb::from_xyxy(50., 10., 80., 40.);
        let mut frame = RgbImage::new(100, 50);
        for i in 0..12 {
            let faces = if i % 2 == 0 {
                vec![poster.clone(), speaker.clone()]
            } else {
                vec![speaker.clone(), jitter.clone()]
            };
            for (x, _, pixel) in frame.enumerate_pixels_mut() {
                *pixel = Rgb([if x < 40 { i % 2 } else { 80 * (i % 2) }; 3]);
            }
            let ready = filter.push(
                DetectedFrame {
                    image: Image::from(frame.clone()),
                    objects: faces,
                    detection: Y::default(),
                    is_cut: i == 9,
                },
                &single,
            );
            let faces = &ready[0].objects;
            assert!(faces.iter().any(|face| face.cx() == speaker.cx()));
            assert_eq!(
                faces.len(),
                if (6..9).contains(&i) { 1 } else { 2 },
                "frame {i}"
            );
        }
    }

    #[test]
    fn motion_in_either_signal_or_a_missing_detection_restarts_the_clock() {
        let mut filter = StillFaces::new(2.);
        let mut frame = RgbImage::new(100, 50);
        for i in 0..20 {
            let face = Hbb::from_cxcywh(20. + i.min(6) as f32, 25., 20., 20.);
            if i == 11 {
                frame.fill(100);
            }
            let faces = if i == 16 { vec![] } else { vec![face] };
            filter.track(&frame, &faces, false);
            assert_eq!(
                filter.tracks.iter().any(|t| t.elapsed >= filter.window),
                matches!(i, 10 | 15),
                "frame {i}"
            );
        }
    }
}
