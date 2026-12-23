use crate::cli::Args;
use crate::config::{self, JOINT_MODEL};
use crate::followed_faces::continuation_limit;
use crate::{inference, metrics};
use anyhow::{Context, Result, ensure};
use usls::{Device, Hbb, Image, Model, Runtime, models::YOLO};

const NAME: &str = "DEIMv2-Wholebody34 N";

pub(crate) struct JointModel(Runtime<YOLO>);

impl JointModel {
    pub(crate) fn load(args: &Args) -> Result<Option<Self>> {
        if continuation_limit(args).is_none() {
            return Ok(None);
        }
        let device = args.device.parse()?;
        if matches!(
            device,
            Device::Cuda(_) | Device::TensorRt(_) | Device::NvRtx(_)
        ) {
            eprintln!("{NAME} head and body fallback disabled on {}", args.device);
            return Ok(None);
        }
        let model = (|| YOLO::new(config::joint_model(device)?.commit()?))()
            .with_context(|| format!("load {NAME} ({JOINT_MODEL})"))?;
        Ok(Some(Self(model)))
    }

    pub(crate) fn detect(&mut self, image: &Image) -> Result<Vec<Hbb>> {
        let mut results = metrics::time("joint", || {
            inference::run(|| self.0.forward(std::slice::from_ref(image)))
        })
        .with_context(|| format!("run {NAME} ({JOINT_MODEL})"))?;
        ensure!(
            results.len() == 1,
            "{NAME} returned {} results for one frame",
            results.len()
        );
        Ok(std::mem::take(&mut results[0].hbbs))
    }
}
