use crate::cli::Args;
use crate::config;
use crate::followed_faces::started_from_behind;
use crate::still_faces::{DetectedFrame, MAX_OPENING_BYTES};
use anyhow::{Context, Result, ensure};
use std::collections::VecDeque;
use usls::{Image, Model, Runtime, Y, models::DINO};

const DIMENSIONS: usize = 512;
const GRAPHIC_PROMPTS: usize = 8;
const PROMPTS: &[u8; 18 * DIMENSIONS * 4] = include_bytes!("graphic_prompts.bin");

pub(crate) fn enabled(args: &Args) -> bool {
    args.keep_text && !args.prioritize_text
}

pub(crate) fn has_subject(frame: &DetectedFrame, args: &Args) -> bool {
    // A track started from behind can be a printed person on a graphic.
    frame
        .crop_objects(args)
        .into_iter()
        .any(|object| !started_from_behind(object, args))
}

pub(crate) struct Graphics(Runtime<DINO>);

impl Graphics {
    pub(crate) fn new() -> Result<Self> {
        // DINO is usls's image-only encoder and exposes CLIP's first output as an embedding.
        config::clip_image()
            .and_then(|config| DINO::new(config.commit()?))
            .map(Self)
            .with_context(|| format!("load CLIP ViT-B/32 ({})", config::CLIP_IMAGE_MODEL))
    }

    pub(crate) fn probability(&mut self, image: &Image) -> Result<f32> {
        let output = crate::inference::run(|| self.0.encode_images(std::slice::from_ref(image)))?;
        graphic_probability(output.embedding.0.iter().copied().collect())
    }
}

fn graphic_probability(embedding: Vec<f32>) -> Result<f32> {
    ensure!(
        embedding.len() == DIMENSIONS,
        "unexpected CLIP embedding size"
    );
    let norm = embedding
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt();
    ensure!(norm.is_finite() && norm > 0., "invalid CLIP embedding norm");
    let logits: Vec<_> = PROMPTS
        .chunks_exact(DIMENSIONS * 4)
        .map(|prompt| {
            let dot = prompt
                .chunks_exact(4)
                .zip(&embedding)
                .map(|(bytes, image_value)| {
                    f32::from_le_bytes(bytes.try_into().unwrap()) * (image_value / norm)
                })
                .sum::<f32>();
            dot * 100.
        })
        .collect();
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let weights: Vec<_> = logits.iter().map(|logit| (logit - max).exp()).collect();
    Ok(weights[..GRAPHIC_PROMPTS].iter().sum::<f32>() / weights.iter().sum::<f32>())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Evidence {
    Subject,
    Graphic,
    Miss,
}

pub(crate) struct GraphicFrame {
    pub frame: DetectedFrame,
    pub text: Option<Y>,
    pub is_graphic: bool,
}

impl GraphicFrame {
    pub(crate) fn crop_objects(&self, args: &Args) -> Vec<&usls::Hbb> {
        if self.is_graphic && enabled(args) {
            Vec::new()
        } else {
            self.frame.crop_objects(args)
        }
    }
}

pub(crate) struct GraphicShot {
    pending: VecDeque<(usize, GraphicFrame)>,
    pending_bytes: usize,
    recent: VecDeque<(usize, Evidence)>,
    index: usize,
    subject_end: usize,
    is_graphic: bool,
    horizon: usize,
    lookahead: usize,
    graphic_start: usize,
    minimum: usize,
}

impl GraphicShot {
    pub(crate) fn new(rate: f64) -> Self {
        Self {
            pending: VecDeque::new(),
            pending_bytes: 0,
            recent: VecDeque::new(),
            index: 0,
            subject_end: 0,
            is_graphic: false,
            horizon: ((rate * 0.25).ceil() as usize).max(2),
            lookahead: (rate * 0.5).ceil() as usize,
            graphic_start: 0,
            // A letterbox that comes and goes inside a shot reads as a flash.
            minimum: rate.ceil() as usize,
        }
    }

    pub(crate) fn push(
        &mut self,
        frame: DetectedFrame,
        text: Option<Y>,
        text_area_passes: bool,
        args: &Args,
        classify: impl FnOnce(&Image) -> Result<f32>,
    ) -> Result<Vec<GraphicFrame>> {
        let mut ready = Vec::new();
        if frame.is_cut {
            ready = self.finish();
            self.recent.clear();
            self.index = 0;
            self.subject_end = 0;
            self.is_graphic = false;
        }

        let evidence = if has_subject(&frame, args) {
            Evidence::Subject
        } else if text_area_passes && classify(&frame.image)? >= 0.5 {
            Evidence::Graphic
        } else {
            Evidence::Miss
        };
        let index = self.index;
        self.index += 1;
        if evidence == Evidence::Subject {
            self.subject_end = index + 1;
        }
        if self.recent.len() == self.horizon {
            self.recent.pop_front();
        }
        self.recent.push_back((index, evidence));

        let sought = if self.is_graphic {
            Evidence::Subject
        } else {
            Evidence::Graphic
        };
        let mut supporting = self
            .recent
            .iter()
            .filter(|(_, evidence)| *evidence == sought);
        if let Some(&(first, _)) = supporting.next() {
            if 1 + supporting.count() >= self.horizon.div_ceil(2).max(2) {
                self.is_graphic = !self.is_graphic;
                let start = if !self.is_graphic {
                    if self.is_removable(first) {
                        self.graphic_start
                    } else {
                        first
                    }
                } else if self.index <= self.lookahead {
                    self.subject_end
                } else {
                    first
                };
                if self.is_graphic {
                    self.graphic_start = start;
                }
                for (_, frame) in self.pending.iter_mut().filter(|(index, _)| *index >= start) {
                    frame.is_graphic = self.is_graphic;
                }
                self.recent.clear();
            }
        }

        self.pending_bytes += frame.image.image.as_raw().len();
        self.pending.push_back((
            index,
            GraphicFrame {
                frame,
                text,
                is_graphic: self.is_graphic,
            },
        ));
        // Hold a short graphic until its end is confirmed, so it can still be cropped.
        while self.pending.len() > self.minimum + self.horizon
            || self.pending_bytes > MAX_OPENING_BYTES
        {
            let (_, frame) = self.pending.pop_front().unwrap();
            self.pending_bytes -= frame.frame.image.image.as_raw().len();
            ready.push(frame);
        }
        Ok(ready)
    }

    fn is_removable(&self, end: usize) -> bool {
        // Large frames can reach the byte limit first. Cropping what is left of a
        // delivered graphic would only shorten the flash.
        end - self.graphic_start < self.minimum
            && self
                .pending
                .front()
                .is_some_and(|(index, _)| *index <= self.graphic_start)
    }

    pub(crate) fn finish(&mut self) -> Vec<GraphicFrame> {
        // One that fills its shot stays whole at any length.
        if self.is_graphic && self.graphic_start > 0 && self.is_removable(self.index) {
            for (_, frame) in self
                .pending
                .iter_mut()
                .filter(|(index, _)| *index >= self.graphic_start)
            {
                frame.is_graphic = false;
            }
        }
        self.pending_bytes = 0;
        self.pending.drain(..).map(|(_, frame)| frame).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The CLI clips still pass with a miscounted prompt or an unnormalized embedding.
    #[test]
    fn each_prompt_scores_as_its_own_kind_at_any_embedding_length() {
        for (index, prompt) in PROMPTS.chunks_exact(DIMENSIONS * 4).enumerate() {
            for length in [0.01, 10.] {
                let embedding = prompt
                    .chunks_exact(4)
                    .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()) * length)
                    .collect();
                let probability = graphic_probability(embedding).unwrap();
                assert_eq!(
                    probability >= 0.5,
                    index < 8,
                    "prompt {index} at length {length}: {probability}"
                );
            }
        }
    }

    // 4K frames reach the byte limit before a one-second graphic is confirmed short.
    #[test]
    fn a_partly_delivered_graphic_is_not_trimmed_to_a_shorter_flash() {
        let args = <Args as argh::FromArgs>::from_args(&["land2port"], &["--source", "unused", "--keep-text"]).unwrap();
        let mut shot = GraphicShot::new(24.);
        let mut layouts = Vec::new();
        // The first cut arrives with the buffer full. The second ends a graphic.
        for index in 0..84 {
            let graphic = (24..44).contains(&index) || (60..80).contains(&index);
            let frame = DetectedFrame {
                image: Image::from(image::RgbImage::new(3840, 2160)),
                detection: Y::default(),
                objects: if graphic {
                    vec![]
                } else {
                    vec![usls::Hbb::from_xywh(1800., 900., 200., 200.).with_name("face").with_confidence(0.9)]
                },
                is_cut: matches!(index, 20 | 80),
            };
            let ready = shot.push(frame, None, graphic, &args, |_| Ok(1.)).unwrap();
            layouts.extend(ready.into_iter().map(|frame| frame.is_graphic));
        }
        layouts.extend(shot.finish().into_iter().map(|frame| frame.is_graphic));
        let whole: Vec<_> = (0..84).filter(|&index| layouts[index]).collect();
        assert_eq!(whole, Vec::from_iter((24..44).chain(60..80)));
    }
}
