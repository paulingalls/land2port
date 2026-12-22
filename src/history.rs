use crate::crop::{CropArea, CropResult};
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
