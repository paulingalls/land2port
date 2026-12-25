# Changelog

`xp.py release stamp` writes this file from the notes in `changes/`.

## 0.8.3

With stacked face following, history smoothing can open on one fixed crop
when two faces soon settle into it within the split minimum. Each side can
clip up to a quarter of the narrower face's width until they settle.

In any smoothing mode, a two-face split that shows most of one face in both
panes can separate the faces. A pane can zoom in at 9:8 to keep the other face
out. The original split stays if either pane would be too narrow or a face
would fit too tightly.

Release steps: Standard release.

## 0.8.2

With stacked face following, frame only the larger of two layout faces when the
smaller is less than a third as wide as it is tall and within 0.2% of the source
width of either side. This includes a pair left after dropping a small third
face and leaves out a person mostly outside the picture. Across 134 logs,
side-face width-to-height ratios included 0.16, 0.18 and 0.28, then 0.40 and
above. Whole faces are near 0.7. The side rule takes precedence over the
four-times area rule and can preserve the opening split during a walk-out.

Release steps: Standard release.

## 0.8.1

With stacked face following, a small third face is ignored for layout when
the second-largest face has at least six times its area. In history smoothing,
a single crop can pan with the continuing subject during a refused split while
their face overlaps the crop. It stays put when the shot returns to that crop
within a second, unless the subject's face centre would leave it. A second
person can leave the picture during the pan.

Release steps: Standard release.

With stacked face following, frame only the larger of two faces when its area
is at least four times the smaller's, including the pair left by the small-third
rule. In 11 of 12 logged shots with a typical ratio of at least 4:1, the smaller
face was in the background. A distant second person can be left out. History
smoothing also skips an opening split if the second face becomes small within
the split minimum. A zero minimum disables that opening check.

Release steps: Standard release.

## 0.8.0

Update anyhow, bytes, crossbeam-epoch, h2, imageproc, openssl, rand, rustix, rustls, rustls-webpki, serde_json, tokio and webpki-roots to releases that fix published security advisories.

The latest video-rs release, 0.13.0, pins url to 2.5.8. No crate in the build that depends on url calls the affected Url::origin().

Release steps: None.

Upgrade to ONNX Runtime 1.31. Building now requires Rust 1.92 or newer.
The first CoreML run after upgrading recompiles its cache.

ONNX Runtime 1.31 fixes the memory leak on Arm, so model calls no longer start a
thread each.

Linux GPU builds now require CUDA 13. The Cloud Run image targets CUDA 13.0
and TensorRT 10.13 and has yet to be built or run.

Release steps: Update Rust to 1.92 or newer. If you used `--device trt:0` on Linux, delete `~/.cache/usls/caches/tensorrt` before running the upgrade.

With stacked face following and history smoothing, keep the current split when
it returns within the minimum split duration. A person who leans out briefly
can stay partly outside the picture until they return.

Release steps: None.

Remove the unused slsl dependency and update futures-util to 0.3.34 and hyper to 1.13.1, removing pin-utils from the dependency graph.

Release steps: None.

## 0.7.0

History smoothing with stacked face following now requires a mid-shot split to last at least three seconds by default. Set `--min-split-duration` to adjust it, or set it to zero to restore 0.6.0 behavior.

Release steps: None.

## 0.6.0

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

## 0.5.0

With `--keep-text`, qualifying burned-in subtitles keep the full shot visible,
including when they appear after a cut or disappear between lines of dialogue.

Release steps: None.

Three-person shots keep their split layout as face sizes and spacing change.
When equal panes would show a face twice, the crop prefers a split that shows
each person once.

Release steps: None.

Pre-push secret scans skip commits already published on the destination remote, including trunk commits merged into a branch.

Release steps: None.

## 0.4.0

`--keep-text` preserves and holds full-frame text graphics using CLIP ViT-B/32,
so ordinary scene text alone leaves the subject crop in place.

Release steps: none

## 0.3.1

Use a single crop on the largest detected subject when both stacked panes cover mostly the same area and show the same subjects.

Release steps: none

Fix memory growth during long video conversions on Arm, including when using `--keep-text`.

Release steps: none

## 0.3.0

The crop follows fast movement and holds when detections disappear inside a shot. If a single subject disappears at a side edge or is on course to reach it within a quarter second, the crop returns to the centre after half a second without a return. History smoothing uses look-ahead to start an approximately one-second return pan. Simple smoothing and zero-duration mode switch at the half-second mark. History smoothing also requires a distant face to persist across a quarter-second span before panning to it.

Release steps: Run the release checks and inspect the local framing comparisons.

Burn local styled ASS captions with caller-owned appearance and placement that follows the rendered split seam. Keep the aligned source audio.

Release steps: Send the released version and commit to the clip service.

## 0.2.0

`--captions-file <path.srt>` burns in captions from a local SRT, with no transcription and no API key. The output keeps the source audio, aligned to the video. A blank file delivers the video without captions. A missing file, or one with no readable cue, stops the run before any video is processed. It cannot be combined with `--add-captions`.

Captions now sit on the split in stacked layouts, and stay in the bottom border otherwise. A caption moves on the frame where the layout changes. This applies to `--add-captions` too.

A blank transcript from `--add-captions` now delivers the video without captions instead of failing after the paid call.

Release steps: none.

## 0.1.1

With stacking enabled, a small extra detection no longer breaks up a four-person layout when the fourth-largest face has at least 1.5 times the area of the fifth-largest.

Release steps: None.

A release stamp now updates the version in Cargo.toml and Cargo.lock.

Release steps: None.

## 0.1.0

First tagged version: landscape to 9:16 conversion with subject detection,
stacked layouts for two to four people, cut-aware smoothing, source-accurate
timing and optional captions.
