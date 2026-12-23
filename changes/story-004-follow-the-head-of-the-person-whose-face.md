Bump: minor

On CPU and CoreML, portrait framing can stay with a followed person when they
turn away. A matching head supports the crop until the face returns.

These runs now load a second model (15 MB, Apache-2.0 and DINOv3 licences) at
startup, downloading it on first use. If it cannot be fetched or loaded the
conversion fails, so an offline machine needs it cached first. `--no-follow`
skips it. CUDA and TensorRT runs print one line saying the fallback is off.

While following is on, when no steady pan can keep everyone in view, the default
smoothing picks the one that loses them for the fewest frames.

Release steps: None.
