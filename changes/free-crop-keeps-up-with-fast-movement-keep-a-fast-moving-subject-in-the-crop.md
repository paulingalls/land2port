Bump: patch

The crop follows fast movement and holds when detections disappear inside a shot. If a single subject disappears at a side edge or is on course to reach it within a quarter second, the crop returns to the centre after half a second without a return. History smoothing uses look-ahead to start an approximately one-second return pan. Simple smoothing and zero-duration mode switch at the half-second mark. History smoothing also requires a distant face to persist across a quarter-second span before panning to it.

Release steps: Run the release checks and inspect the local framing comparisons.
