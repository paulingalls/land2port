Bump: minor

With `--object face`, the crop now stays with a person when their face is lost.
`--no-follow` turns all of this off and gives 0.5.0 output.

- A face detected clearly over a quarter second is then followed within the shot
  while its confidence dips, down to two thirds of `--object-prob-threshold`. A
  brief detection in a crowd is not followed.
- When the face is lost, the crop follows that person's head, and their body when
  the head is hidden too. It holds when the match becomes ambiguous.
- A person seen only from behind is framed after a quarter second if they are
  alone or much larger than everyone else. The first face detected clearly over
  a quarter second takes over, and graphics still letterbox with `--keep-text`.
- When no steady pan can keep everyone in view, the default smoothing picks the
  one that loses them for the fewest frames.
- With `--use-stack-crop`, the default smoothing changes a single crop to a split
  mid-shot only when the split lasts for the whole look-ahead (one second by
  default), apart from brief gaps. A shot can still open on a split of about a
  second.

The head and body rules run on CPU and CoreML. CUDA and TensorRT runs print one
line saying they are off. CPU and CoreML runs load a second model (15 MB, Apache-2.0 and DINOv3
licences) at startup, downloading it on first use. If it cannot be fetched or
loaded the conversion fails, so an offline machine needs it cached first.

Footage without faces converts more slowly: a 20-second 1080p clip with CoreML
took 18.5 seconds instead of 8.6.

Release steps: None.
