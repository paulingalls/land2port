# System

**Product**: Land2Port, a command-line converter from landscape video to 9:16
portrait. It detects the subjects (faces by default), chooses a crop for each
frame, smooths the movement and can burn in captions. The footage is
open-ended: news, interviews, dance and music. It runs locally on macOS and as a
Cloud Run GPU job.

**Stack**: One Rust 2024 binary crate, no library target. `usls` (our pinned
fork) runs ONNX models: YOLO for subjects, PP-OCRv5 mobile for text and
CLIP ViT-B/32 on CPU for graphics. FFmpeg is used both linked (`video-rs`,
decode and encode) and as a subprocess (`audio.rs`).
Whisper transcribes over the OpenAI API. Checks use `cargo test`, Python 3
(standard library only), ffmpeg and ffprobe. Always build with `--release`.

**Flow**: `video_source` decodes with integer timestamps → YOLO detects →
`CutDetector` reads source pixels → `followed_faces` selects subjects. A new
face needs the full threshold. Once detections at that threshold span a quarter
second of source time, with no longer gap, it is established: a same-shot match can continue at two thirds of
it, including after a source-time gap of up to 0.25 seconds. A face that never
settles, such as a chance one in a crowd, gets no such support. On CPU and CoreML,
if an established face is missing, DEIMv2-Wholebody34 N runs on the source frame.
A matching head carries a face-sized box. If face and head are missing, the
same inference can supply the associated body. The box follows travel shared
by both edges on each axis. A contested or missed body ends body support until
a face or head returns. The joint model also runs until the first face in a shot is
established. Before it, a head inside a body can start following after a
quarter second of consecutive observations. Its area must be under half its
body's, and it must be alone or have at least four times every rival head's area. Bodies
without heads compete by the same ratio against its body. A face never continues such
a track, since it may be a stranger's; the first established face takes over and only
faces can start tracks until the next cut. A cut clears the matches and
pending admission. CUDA and TensorRT disable joint-model following before
provider setup and report it on stderr. `--no-follow` and other objects use the
full threshold and skip the joint model → `still_faces` drops posters and may
hold a shot's opening → effective `--keep-text` checks OCR area
without selected subjects and scores passing source frames with CLIP to
confirm letterboxing per shot. Head and body support for a followed face
counts as subject evidence. A track started from behind leaves the graphic
decision unchanged →
`ShotTarget` calculates a `Single`, `Stacked` or `Resize` crop. It remembers a
three-face stack arrangement through detection loss and resets it at cuts
→ a smoother picks the crop. With stacking and face following, exactly three faces
are laid out as two if the second-largest has at least six times the smallest's
area. For exactly two faces, including that remaining pair, layout uses only the
larger when it has at least four times the smaller's area. This can leave out a
distant second person. At a typical ratio of 4:1 or higher, 11 of 12 logged shots
had a background second face. For the same pair, layout uses only the larger
when the smaller is under a third as wide as tall and within 0.2% of the source
width of either side, leaving out a person mostly outside the picture. Across
134 logs, side faces had width-to-height ratios of 0.16, 0.18 and 0.28, then
0.40 and above. Whole faces are near 0.7. History smoothing holds an existing
split through ratio crossings shorter than a quarter of its window. Simple smoothing and
`--smooth-duration 0` choose layout per frame. With history smoothing, stacking
and face following, `--min-split-duration` (default 3 seconds) checks mid-shot split
admission beyond the smoothing window. It skips a change between splits when the
first split returns within the minimum. A refused split can pan with the
continuing subject while their face overlaps the single crop. It holds when the
shot returns to that crop within a second and their face centre stays inside.
History can also open on one fixed crop centred on two layout faces when they
settle into a single crop within the minimum. Each side may clip up to a quarter
of the narrower face's width until they settle. A change in face count or an
unconfirmed fit keeps the split.
History opens on the larger face if the split would end within the minimum
under the four-times area rule and the second face does not grow back within
the smoothing window. The side rule takes precedence when both apply and can
preserve the opening split during a walk-out. If the look-ahead ends before
the area change is confirmed, the split stays. Zero disables the minimum, the
hold between splits, the opening-split check and following through refused splits.
A two-face split with stacking and face following separates the faces in any
smoothing mode if more than half of a face's width shows in both panes. A pane
zooms in at 9:8 as needed. The original split stays if a pane needs less than
60% of its full width or a face fits too tightly. The opening crop decision
takes precedence over pane separation.
A longer smoothing window takes precedence. Extra look-ahead buffers RGB
frames at about `width × height × 3` bytes each, with no cap →
`image::create_cropped_image` renders →
`video_sink` encodes on its own thread and pairs each frame with its queued time.
`--prioritize-text` bypasses CLIP and uses the per-frame OCR area rule.
Before conversion, effective `--keep-text` scans local regular files for burned-in
subtitles. `subtitles` uses source cuts and OCR of the lower 40% at each cut and
about once per source second. A centred pair with staggered left edges must hold
for three consecutive samples (about two seconds). A single line, or
both lines of a pair, can match confirmed positions in one sample anywhere in the clip. Confirmed shots letterbox from
cut to end, including late arrivals and gaps of up to 15 seconds. A longer gap
gets ordinary framing. A plain shot of under a second between two letterboxed
ones is letterboxed too. Other sources skip the scan with
a message. `--prioritize-text` disables it. On 15 real clips with CoreML,
`subtitle_scan` took 5% to 18% of the conversion, mostly decoding.
The sink records caption placement changes on that clock using the seam reported
by the renderer. `caption_layout` splits converted ASS cues at those changes.
With either caption flag, `main.rs` extracts aligned audio, burns in captions
and muxes the audio back. `--captions-file` stages a local SRT or styled `.ass`
before video processing and skips burn-in for blank files. `ass_captions`
checks caller ASS structure, placement overrides and libass font selection.
Styled ASS keeps caller styling and uses the rendered seam in split layouts.
`--add-captions` obtains the SRT from Whisper after audio extraction.

**Surfaces & acceptance**:

| Surface | Harness | Not covered |
|---|---|---|
| CLI conversion | `python3 .githooks/smoke.py` checks size, frame count, times, damaged input and text layouts on CPU. `python3 .githooks/captions.py` checks subject framing and split layout using decoded pixels from synthetic faces | Real footage and accelerated providers |
| Captions and audio | `python3 .githooks/captions.py` and `python3 .githooks/styled_captions.py` check decoded placement, SRT and ASS cues, audio alignment, frame times and input errors through the CLI. `cargo test --release audio::` covers audio extraction, MP3 alignment and mux limits | Paid API transcription has no end-to-end test |
| Preview window (no `--headless`) | None | All of it |
| Cloud Run, CUDA, TensorRT | None automated; `deploy/` and `bench/run-bench-cloud.sh` by hand, with approval | All of it |

Framing changes also need a real clip run and a look at the output: subjects,
shot boundaries and transitions. `bench/run-bench.sh LABEL INPUT --device coreml
--object face --use-stack-crop` records a run and `bench/compare.sh BASE
CANDIDATE` compares two. A deliberate framing change is expected to fail the
similarity gate. CPU results say nothing about GPU speed or provider selection.

**Sample footage**: `video/` links to `land2port-media/`, a private folder beside
the main checkout that every clone shares. Treat it as read-only and write
outputs to `runs/`. Record results in `docs/measurements/` under generic clip
names. A machine without the folder can still run every hook.

**Layout**:
- `src/main.rs`: run order, output paths, caption stage
- `src/video_processor.rs`: main loop and the trait both smoothers implement
- `src/history_smoothing_video_processor.rs` (default), `src/simple_smoothing_video_processor.rs`
- `src/graphics.rs`: CLIP scoring and bounded shot confirmation
- `src/subtitles.rs`: OCR prepass and burned-in subtitle shot decisions
- `src/crop.rs`: layout choice by subject count
- `src/image.rs`: cut detection and rendering, including the stack seam
- `src/video_source.rs`, `src/video_sink.rs`: timing in and out
- `src/config.rs`: model references and the CoreML workarounds. The joint model
  is a runtime-fetched [repackaged PINTO model zoo 472 export](https://huggingface.co/paulingalls/deimv2-wholebody34-n-onnx)
  under Apache-2.0 and DINOv3. Eligible runs fail on download or load errors.
- `lefthook.yml`, `.githooks/check.sh`: every check
- `docs/research.md`: models, settings and designs already tried, with results; read
  it before repeating a study
- `docs/code-review-findings.md`: older backlog; confirm an item still applies first

**Worktree setup**: automatic. XP runs `scripts/worktree-setup.sh` in each new
worktree: it checks tools, installs hooks, links `video/`, builds, fetches model
weights and runs the smoke test. Run it once by hand after cloning; the FFmpeg
development libraries and Clang must already be installed.
`scripts/worktree-teardown.sh` frees the build. Anything new that a worktree
needs goes in these scripts.

**Releases**: a branch that lands through XP adds `changes/<branch>.md` with one
`Bump: major|minor|patch` line, the user-visible change and a `Release steps:`
line. It never edits `CHANGELOG.md`. After merge, `xp.py release stamp` on clean
`main` folds the notes into `CHANGELOG.md`, tags and pushes. The pre-commit hook
copies the staged release version into `Cargo.toml` and updates `Cargo.lock`.
On the stamp's clean-main checkout, clear a failed stamp with `git reset --hard`
before rerunning it. Stamping deploys nothing.

**Conventions**:
- Outputs are silent unless `--captions-file` or `--add-captions` is set.
- `runs/` receives a directory per run, tests included, under the current
  directory. Set `LAND2PORT_RUNS_DIR` to redirect it.
- A framing change is checked against two-, three- and four-person clips. Before
  story review it is also tried on real footage it was not tuned on, including
  shots with an audience and with passers-by. Synthetic tests and familiar clips
  have missed faults that showed up there.
- Changes to smoothing cover history, simple and `--smooth-duration 0`.
- Existing files are not `rustfmt` clean. Do not mix a reformat into a change.
- `CLAUDE.md` owns build, dependency and deployment notes; do not repeat them here.
