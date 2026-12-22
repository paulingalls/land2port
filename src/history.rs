use crate::cli::Args;
use anyhow::Result;
use crate::crop::{self, CropArea, CropResult};
use std::collections::VecDeque;
use usls::Image;

pub struct FrameData {
    pub crop: CropResult,
    pub image: Image,
    pub object_count: usize,
    pub centres: Vec<f32>,
    pub counted: Option<CropArea>,
}

pub type CropHistory = VecDeque<FrameData>;

#[derive(Default)]
pub(crate) struct ShotTarget {
    last_subject: Option<crop::CropResult>,
}

impl ShotTarget {
    pub(crate) fn resolve(
        &mut self,
        objects: &[&usls::Hbb],
        is_graphic: bool,
        is_cut: bool,
        width: f32,
        height: f32,
        args: &Args,
    ) -> Result<crop::CropResult> {
        if is_cut {
            self.last_subject = None;
        }
        let calculated = if args.prioritize_text && is_graphic {
            crop::CropResult::Resize(crop::CropArea::new(
                0.0,
                0.0,
                width,
                height,
            ))
        } else {
            crop::calculate_crop(
                args.use_stack_crop,
                is_graphic,
                width,
                height,
                objects,
            )?
        };
        if matches!(calculated, crop::CropResult::Resize(_)) {
            return Ok(calculated);
        }
        if objects.is_empty() {
            return Ok(self.last_subject.clone().unwrap_or(calculated));
        }
        self.last_subject = Some(calculated.clone());
        Ok(calculated)
    }
}
