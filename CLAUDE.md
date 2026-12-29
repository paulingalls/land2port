# CLAUDE.md

This file provides guidance to coding agents working in this repository. `AGENTS.md` is a symlink to it.

## Commands

```bash
cargo build --release        # Always use --release
cargo test
cargo run --release -- --source ./video/input.mp4 --headless
RUST_LOG=debug cargo run --release -- ...   # Debug output
```

After cloning, run `sh scripts/worktree-setup.sh` once: it checks tools, installs the git hooks, builds, fetches models and runs the smoke test. `.xp/system.md` covers checks, sample footage and releases.

**Prerequisites:** Rust 1.92 or newer (edition 2024), ffmpeg, `OPENAI_API_KEY` (for `--add-captions`).

**Notable CLI args** (full list in `cli.rs`): `--object` (face/head/person/car/...), `--device` (`cpu:0` default, `cuda:0`, `coreml`, `trt:0`), `--scale` (n/s/m/l), `--ver` (model version), `--output-filepath` (copies final video out of `runs/`), `--add-captions` (paid API), `--captions-file` (local SRT or `.ass`, no API), `--keep-text`/`--prioritize-text`, `--min-area-ratio` (default `0.05`; drops detections smaller than this fraction of the largest detection's area so incidental faces—e.g. on a book cover—don't inflate the object count into a subject-splitting stacked crop; `0` disables, `sports ball` exempt; see `filter_small_relative_objects` in `video_processor_utils.rs`).

## Architecture

Landscape-to-portrait (9:16) video converter: YOLO object detection → crop calculation → smoothed frame output.

**Pipeline:** `main.rs` → `cli.rs` → `config.rs` → VideoProcessor loop (`crop.rs` + smoothing) → optional audio/captions (`audio.rs`, `transcript.rs`, `caption_layout.rs`).

**Two VideoProcessor implementations** (strategy pattern, trait in `video_processor.rs`):
- `HistorySmoothingVideoProcessor` — default, history-based interpolation
- `SimpleSmoothingVideoProcessor` — `--use-simple-smoothing`, previous-frame-only comparison

`crop.rs` chooses a single crop or an opt-in stack for two, three or four subjects. `still_faces.rs` filters static face detections and can hold the opening of a shot to apply that decision from the first frame. `video_processor.rs` detects cuts on source pixels before annotations, then shares each cut with the face tracker and smoother.

**CoreML note (`config.rs`):** the hub face ONNX has symbolic input dims; without pinning them (`with_model_dimension_overrides` batch=1/height=640/width=640) ORT's CoreML EP rejects the whole graph and silently runs on CPU (5-10x slower, GPU/ANE idle). The face path also sets CoreML model format `1` (NeuralNetwork) because ORT 1.24 mis-partitioned the graph under MLProgram (`Feature ..._attn_Gather_2_output_0 is required but not specified`). MLProgram partitioning for this graph remains unverified on ORT 1.31. The head model is static (800x800) and needs neither.

**Key modules:** `image.rs` (cut detection via image similarity), `history.rs` (frame/crop history), `video_processor_utils.rs` (shared helpers), `video_source.rs` (decode and presentation times), `video_sink.rs` (output encoding), `caption_layout.rs` (caption position per rendered layout, written as ASS because ffmpeg ignores position tags in SRT), `config.rs` (maps CLI args to remote model references resolved+cached at runtime by usls's `Hub` — face → HF `deepghs/yolo-face`, head → `jamjamjon/assets` default hub; weights are no longer vendored so the code can be MIT-licensed, see `NOTICE.md`. A local `./model/<file>.onnx` still wins if present).

CPU and CoreML face following also load DEIMv2-Wholebody34 N from the
[repackaged PINTO model zoo 472 export](https://huggingface.co/paulingalls/deimv2-wholebody34-n-onnx)
at startup. The model uses Apache-2.0 and the DINOv3 license (see `NOTICE.md`).
`joint_model.rs` owns loading and inference. CUDA, TensorRT, `--no-follow` and
object modes other than `face` skip the joint model. See the Flow in
[`.xp/system.md`](.xp/system.md) for the following rules.

**Playback timing** uses integer FFmpeg stream ticks relative to the first displayed frame. The sink pairs the delayed crops with their source times in order. The average frame rate sizes the smoothing window. H.264 frame reordering is disabled because a gap near EOF can otherwise leave the MP4 track shorter than the final frame. Verify decoded timestamps, final duration, and audio offsets. Use a local SRT for caption tests to avoid invoking transcription.

## Build Notes

- `build.rs` sets macOS `-fapple-link-rtlib` linker flag
- `usls` from the fork `paulingalls/usls`, branch `ort-rc.15`, pinned at `fe7d79d`. Upstream `c15ad77` plus `with_model_dimension_overrides` for the static face input in `config.rs`, video-rs 0.13, and ort rc.15. The fork sends CoreML booleans as numbers until [pykeio/ort#668](https://github.com/pykeio/ort/issues/668) ships in an ort release, versions the CoreML cache by runtime to avoid incompatible partitions, and uses `PreferCPU` so macOS CPU sessions stay on CPU. `video`+`viewer` features; **device features are platform-gated** in `Cargo.toml` via `[target.'cfg(...)']` — `coreml` on macOS, `cuda`+`tensorrt` on Linux (so the Docker/Cloud Run build needs no Cargo.toml patching)
- `video-rs` 0.13.0 from crates.io
- `ffmpeg-next` may need pinning to match the locally installed ffmpeg (e.g. `cargo update -p ffmpeg-next --precise 9.1.0` for system ffmpeg 9.1.x), else its non-exhaustive enum matches fail to compile
- Output goes to `runs/YYYYMMDD_HHMMSS_ffffff/`

## Deployment (Cloud Run GPU + TensorRT)

`deploy/` runs the converter as a Cloud Run Job on an NVIDIA L4 GPU with the TensorRT execution provider (`--device trt:0`).

- **`Dockerfile.gcloud`** — 3-stage `linux/amd64` build: pulls TensorRT 10.13 libraries from the NGC `25.10` container, builds on `cuda:13.0.2-cudnn-devel-ubuntu24.04`, and uses the matching `runtime` image. This image has yet to be built or run. The Ubuntu 24.04 base (glibc 2.39) is required — `ort`'s prebuilt ONNX Runtime references glibc ≥2.38 symbols (`__isoc23_*`), so the older ubuntu22.04/glibc 2.35 base failed to link. No `Cargo.toml` patching is needed: device features are platform-gated (see Build Notes), so the Linux build picks up `cuda`+`tensorrt` and never pulls `coreml`. Copies ONNX Runtime provider `.so`s and TensorRT libs into the image. Model weights are **not** baked in — usls downloads them on first use into the local usls cache (only the TensorRT engine cache is persisted to GCS), so they re-download per execution.
- **`entrypoint.sh`** — symlinks `/root/.cache/usls/caches/tensorrt` → `/data/cache/tensorrt-10.13` (GCS FUSE) so the TensorRT engine cache persists across executions. The directory includes the TensorRT version because engines built by another version fail to load. Only this cache is symlinked — model downloads stay on local disk to avoid cross-device rename errors.
- I/O is via a GCS bucket (`<project-id>-land2port`) mounted at `/data`, with `input/` and `output/` folders. Jobs read `/data/input/X.mp4` and write `--output-filepath /data/output/X.mp4`.

**Workflow scripts** (each reads project/region from `gcloud config`, except `deploy-gcloud-mam.sh`, which takes the project, an existing bucket and a service account as arguments):
- `deploy-gcloud.sh [job-name]` — one-time: enable APIs, create Artifact Registry repo, build+push, create the Job with GPU + GCS volume, grant storage IAM.
- `update-gcloud.sh [job-name]` — rebuild + push + update the Job's image (use after code changes).
- `upload-video.sh <file>` / `download-video.sh <file>` — move videos in/out of the bucket.
- `run-job.sh <file> [opts]` — execute the job on an uploaded video; wraps converter flags into the `--args` list.
