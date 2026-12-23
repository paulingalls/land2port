# Changelog

`xp.py release stamp` writes this file from the notes in `changes/`.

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
