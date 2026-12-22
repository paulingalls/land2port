Bump: minor

`--captions-file <path.srt>` burns in captions from a local SRT, with no transcription and no API key. The output keeps the source audio, aligned to the video. A blank file delivers the video without captions. A missing file, or one with no readable cue, stops the run before any video is processed. It cannot be combined with `--add-captions`.

Captions now sit on the split in stacked layouts, and stay in the bottom border otherwise. A caption moves on the frame where the layout changes. This applies to `--add-captions` too.

A blank transcript from `--add-captions` now delivers the video without captions instead of failing after the paid call.

Release steps: none.
