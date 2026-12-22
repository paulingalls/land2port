# Changelog

`xp.py release stamp` writes this file from the notes in `changes/`.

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
