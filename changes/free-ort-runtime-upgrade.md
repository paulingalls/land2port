Bump: minor

Upgrade to ONNX Runtime 1.31. Building now requires Rust 1.92 or newer.
The first CoreML run after upgrading recompiles its cache.

ONNX Runtime 1.31 fixes the memory leak on Arm, so model calls no longer start a
thread each.

Linux GPU builds now require CUDA 13. The Cloud Run image targets CUDA 13.0
and TensorRT 10.13 and has yet to be built or run.

Release steps: Update Rust to 1.92 or newer. If you used `--device trt:0` on Linux, delete `~/.cache/usls/caches/tensorrt` before running the upgrade.
