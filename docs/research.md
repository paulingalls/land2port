# Research notes

What was tried between 2026-12-21 and 2026-12-23, what it showed, and what was
rejected, so nobody has to pay to learn it again. Scores of shipped versions are in
[`measurements/`](measurements/README.md). The footage is private, so clips are
described, not named.

How far to trust these numbers: samples are small, most labels are one person's
reading, and "tuned" footage was used to develop the rule it scores. Timings come
from one Apple Silicon Mac, often with other work running.

## What good framing means

Product decisions made after watching the videos:

- Splits are for mostly static scenes such as interviews. A brief split in fast
  footage is the visible fault, more than a lost frame.
- An interview should show every interaction between the people.
- Sport should follow the ball, not people. A split there looks wrong.
- Within a shot the crop pans; it does not jump. It holds when the subject is lost.
  Keeping the subject visible outranks a slow pan.
- Footage shown beside a speaker is usually the point, so keep both in view.

## Detection settings

Compared on 32 clips with `--object face --use-stack-crop`, looking wherever the
framing changed for more than a few frames.

| Setting | Clips changed | Result |
| --- | --- | --- |
| `--object-prob-threshold` 0.6 (default 0.75) | 20 | Worse: bystanders and faces printed on banners move or split the crop |
| `--min-area-ratio` 0.02 (default 0.05) | 7 | Worse: presenters pushed off-centre or split with background |
| `--min-area-ratio` 0.1 | 7 | Mostly better for lone presenters, but it drops a speaker's companion footage, so the default stayed |
| Cut threshold 0.3 (default 0.4) | 1 | Worse: misses a real cut |
| Cut threshold 0.5 | 3 | No clear gain |

An untested idea: accept a weaker face only when nothing else passes and it is
reasonably large. At 0.65 and 5% of the frame width this gave 8 of 217 faceless
frames a subject. The numbers were picked on those same frames.

Head, person and ball modes, simple smoothing, `--prioritize-text` and unstacked
output were not part of this comparison.

## Face, head and body models

Bigger or different YOLO face models were no clear win. On 828 frames from 25 videos
at the default threshold, v11 large cut faceless frames from 217 to 205 but lost 24
faces that v11 small finds. Medium v11 lost 39 and medium v8 lost 106.

Median CoreML time per frame, run alone:

| Model | ms |
| --- | --- |
| Face YOLO v11 s / m / l | 8.1 / 16.0 / 19.4 |
| Face YOLO v10 m | 11.7 |
| Person YOLO11 s | 8.6 |
| Person D-FINE s / RF-DETR nano | 20.3 / 19.9 |
| Head YOLO v8 | 49.4 |

Two joint models that find faces, heads and bodies together were tried inside the
converter. Share of frames with no detection:

| Clip | Face only | Head v8 | YOLO-Wholebody34 S | DEIMv2-Wholebody34 N |
| --- | --- | --- | --- | --- |
| Dance | 52% | 10% | 4% | 2% |
| Correspondent | 48% | 35% | 20% | 25% |
| Concert | 40% | 31% | 23% | 16% |
| Street protest | 66% | 39% | 69% | 42% |

- **DEIMv2-Wholebody34 N was chosen.** The YOLO one is faster, but it missed obvious
  heads in the protest and saw heads in darkness at the concert.
- Heads must be a fallback only. Used throughout, they chase distant people and cut
  off faces in close-ups.
- CoreML rejected the original DEIMv2 export because of `MaxPool` with `ceil_mode` 1.
  Setting it to 0 changes nothing at stride 1. Every box at 0.5 or above matched the
  CPU original on 300 frames. The published copy has this fix.
- Its input is BGR 0–255 stretched to 640×640. It loads as a YOLOv10 model. It needs
  CoreML's MLProgram format; NeuralNetwork fails on a slice.

## Following a person

- Following a lost face cut missed frames on tuned footage from 616 to 334, but left
  unseen footage at 51. The gain is mostly performers who turn away from the camera.
- A chance face in a crowd must not be followed. Requiring a quarter second at full
  confidence first fixed that.
- Someone facing away can still be left for a passer-by who shows a face.
- Where a face was when it was lost separates leaving the frame from being hidden. A
  timed drift back to centre loses people who are only hidden for a second or two.

## Splits and layouts

- **Repeated panes:** ordinary splits share at most about 31% of their picture. The
  one bad split shared 95%. The rule uses a single crop above half.
- **Three people:** a face-size limit tested on every frame makes the layout flip.
  A held layout is therefore left only when one face is over three times the next.
- **Short splits:** in 51 clips, the brief mid-shot splits ran 1.7 to 2.4 seconds,
  all in busy footage. Splits in interviews ran 7.4 seconds or more. That gap is why
  `--min-split-duration` defaults to 3. On 18 other clips, splits under three seconds
  went from 7 to 0 and interview splits did not change.

With stacked face following and history smoothing, the minimum also keeps the
on-screen split when a dissimilar split is selected and the original returns.
The return needs a quarter window of consecutive similar targets (at least two
frames) within the same look-ahead. A cut ends the search for a return.
A simulation on logged targets from 23 clips held the brief returning changes
and kept the two lasting changes on their original frames. In one further clip,
the original splits never returned within the minimum, so the rule could not
hold those changes. Rendered synthetic tests confirm that brief pane
rearrangements and position jumps are held and lasting changes keep their timing.

The finished build was then run on eight of those clips. All three brief changes
were gone, and the six clips without one were framed the same on every frame.
After a held change the camera stays where it was, so later framing can differ
from 0.7.0 by up to 87 pixels of a 1920-wide source. A portrait on the wall
counts as a face: with it covered, 0.7.0 kept one of the three changes, and the
new build had none with or without it.

In about 50 logged clips, only the unwanted third-face layout reached a 6:1
ratio between the second-largest and smallest faces. Sports footage reached
3:1 to 5.3:1, where a lower cutoff would switch layouts as the face sizes changed.

With stacking and face following, exactly two faces use one crop on the larger
when its area is at least four times the smaller's. The rule also applies to the
pair left by the small-third rule. Of 12 logged shots with a typical ratio of at
least 4:1, 11 had a background second face and one was arguable. A three-person
podcast reached 2.77:1 between its largest and smallest faces. The 4:1 threshold
can leave a distant second person out of the picture. History smoothing keeps an
existing split through ratio crossings shorter than a quarter of its window.
Simple smoothing and `--smooth-duration 0` choose the layout per frame.

For the same pair, including a pair left by the small-third rule, a smaller
face with width under a third of its height and an edge within 0.2% of the
source width of either side is dropped from the layout. This leaves out a
person mostly outside the picture. Across 134 saved logs, observed side-face
width-to-height ratios included 0.16, 0.18 and 0.28, then 0.40 and above. Whole
faces are near 0.7. The margin allows for detections that stop just short of
the side.

In a 71-second couch podcast with a cut-off second face, frames asking for a split
fell from 909 to 2. Of 16 one-minute passages chosen before viewing, the logs of
0.8.1 met the rule in three. In two the framing changed: one bad split ended earlier,
and one split began a frame later. The three-person podcast was unchanged. The side rule left some
two-face splits showing the same person twice. Pane separation now handles these
when each face can fit comfortably in its own pane.
`docs/measurements/edge-cut-face.tsv` compares 0.8.1 (02bcc7b) with this rule.

On 16 passages chosen before viewing, the two-face rule met a face small enough in
eight. In sampled frames most of those looked the same or better. Two were mixed. In
`museum-visitor` the crop stays with the larger face as it leaves and shows an empty
wall for about a second. In `concert-c` a drummer seen from behind loses his pane.
In `interview-b` a three-second split at the end of the excerpt was refused, because
it began three frames later and no longer met the minimum; in the longer excerpt it
is kept. The podcast was unchanged on all 2,990 frames.
`docs/measurements/small-second-face.tsv` has every clip, before (2f2dff2) and after.

An early refused-split pan crossed empty space to reach a subject outside the
crop. The pan now requires the chosen face to overlap the crop on each frame.
Following every such person made the camera swing out and back in under a second
on two of 18 passages chosen before viewing. A crop the shot returns to within a
second is now left only for someone whose face centre would leave it.

On the four clips with a clear main person, frames where the held crop hid over a
quarter of the largest face's width fell from 89 to 32; one of them stayed at 9.
In `street-two-men` they rose from 17 to 60, because the small-third-face rule turns
its flickering splits into one refused split. The crop then follows the speaker, and
the largest face belongs to a second man who leaves the picture. The user accepted
that. `docs/measurements/held-crops.tsv` has every clip. The two passages that shaped
the return rule are marked tuned there, which leaves 16 untuned. The count means
little where `largest_face` is `crowd`, `background` or `other` (not the person
followed).

History smoothing can open on the larger face when the four-times area rule
holds long enough to confirm the layout within `--min-split-duration`. The side
rule takes precedence when both apply and can preserve the opening split as
a person walks out of frame. A face that grows back within the smoothing window
keeps the split, as it does mid-shot. So does one that shrinks so late in the
minimum that the look-ahead cannot tell.

With stacked face following, history smoothing can also replace an opening
two-face split with one fixed crop centred on the pair. It uses that crop if
both layout faces settle into a single crop within the minimum and neither
side clips more than a quarter of the narrower face's width until they settle.
A change in face count or an unconfirmed fit keeps the split. A zero minimum
disables the opening checks.

In any smoothing mode, a two-face split with more than half of either face's
width visible in both panes can frame each face separately. A pane can zoom in
at 9:8 to exclude the other face. If either pane needs less than 60% of its full
width, or a face fails to fit comfortably, the original split stays.

On 21 clips the two rules changed the picture in two, the ones they were made for.
In `couch-podcast-n` two opening splits of 0.1 and 0.4 seconds are gone. In
`couch-podcast-f` one person showed in both panes for about three seconds and no longer
does; the other person's pane is zoomed in by about a fifth. Nine of the clips came from
passages chosen before viewing. None of them changed, so neither rule has been seen
working on untuned footage. An older brief opening split of about 0.8 seconds in
`interview-e` remains. `docs/measurements/close-pair-splits.tsv` compares 0.8.2
(0bd48db) with these rules.

### Rejected: planning each shot as a whole

A prototype read a whole shot, tracked the people and picked one layout for it. The
bar was set before testing: preferred by the viewer, and the wrong layout in at most
one shot in 20. All picks were blind.

| Round | Planner preferred | 0.6.0 preferred | Same | Wrong layouts |
| --- | --- | --- | --- | --- |
| 1 | 8 | 5 | 4 | 3 of 56 shots |
| 2, new clips | 10 | 16 | 1 | 6 of 94 shots |

Round 1's three clear losses were all splits of moving people. A "people stay put" rule
fixed those, but round 2's losses had no single cause: a person seen from behind taken
as the main one, a split before the guest appears, a two-box conversation left unsplit,
a room with two groups cropped to one. The idea was dropped. The layouts it got wrong
in round 2 were counted by a reader who was not blind.

## Text and graphics (`--keep-text`)

144 faceless frames were labelled by eye before scoring: 23 graphics, 96 ordinary
scenes, 25 judgement calls.

| Approach | Graphics kept | Scenes wrongly letterboxed |
| --- | --- | --- |
| Text area alone (0.3.0) | 23 of 23 | 45 of 96 |
| Four other PP-OCRv5 and v6 text detectors, each at its best setting | 23 of 23 | 18 to 26 of 96 |
| Text area, then CLIP ViT-B/32 asked "graphic or scene?" | 23 of 23 | 3 of 96 |

- A better text detector does not solve this. Knowing what the picture is does.
- A graphic that shares a shot with people must last a second. Without that, a face
  lost for an instant makes a letterbox flash.
- Still wrong: some wide shots with headline straps are letterboxed, framed photos can
  go either way, and an illustrated shot can change layout partway through.

### Subtitles

- One subtitle line cannot be told from other text by position alone. Being centred in
  the frame also fails, because a translation can be centred on its own box.
- What works is two stacked low lines that share a centre but not a left edge, held for
  about a second or more. Headline straps are left-aligned. This gave one false match in
  the study, a T-shirt, and never a strap.
- Decide per shot, not per video: a video can contain a short subtitled section.
- Once a position is confirmed, a single later reading there is enough. Requiring two
  seconds in every shot missed quick shots.
- Wipes and dissolves are not detected as cuts, which is why a shot stops being
  letterboxed after 15 seconds without subtitles.
- Not solved: videos with only one-line subtitles. No unseen footage had subtitles, so
  the miss rate on new videos is unknown.
- The scan takes 5% to 18% of conversion time, mostly the second decode.

## ONNX Runtime

- **Memory leak on Arm.** In 1.24.2 the KleidiAI convolutions cache entries that depend
  on the input, in the calling thread, and never free them. Five parallel conversions
  reached 221 GB. Running each inference on a short-lived thread freed them, for about
  3% more time with `--keep-text`. 1.31 no longer keys the cache on the input, so that
  thread was removed. Calling the models directly, a CPU run with `--keep-text` grew by
  22 MB from 20 to 320 frames, against 2,888 MB from 20 to 160 on 1.24.2. The memory
  check in `.githooks/smoke.py` fails if the leak returns.
- **Newer is not faster on CoreML.** Face v11 small took 8.3, 8.5 and 9.1 ms on 1.24,
  1.28 and 1.31.
- **`ort` 2.0.0-rc.15 has three traps**, all handled in our `usls` fork:
  - It sends boolean provider options as `true` and `false`. CoreML accepts only `1`,
    so static shapes were silently off: 1.8 GB more memory and about 5 seconds more
    start-up (pykeio/ort#668).
  - CoreML cache entries are numbered by model part. Another runtime version divides
    the model differently, so an old cache breaks the joint model. The cache directory
    must name the runtime version.
  - It asks the runtime to choose a device by default. On macOS 1.31 then adds CoreML
    to CPU sessions, which looks like a very fast CPU and fails on some models.
- With those handled, framing matched 0.7.0 on every frame of eight real clips, and peak
  memory fell by about 0.3 GB.
- The prebuilt Linux runtime 1.31 needs CUDA 13, cuDNN 9, TensorRT 10 and glibc 2.38.
  TensorRT 11 images do not fit.

## Method

- Choose test passages before viewing any output, and freeze the rule first. A passage
  that has shaped a rule is tuned from then on.
- Try framing changes on real, unseen footage with an audience or passers-by before
  review. Synthetic tests missed the crowd-face fault, and
  the unit tests passed with all three `ort` traps present.
- Convert only the clips a change could affect, plus one control. Compare the crop on
  every frame first and watch only where it differs.
- Test with `--keep-text` on and off. Without it, a map losing its edge labels is the
  setting, not a fault.
- Run at most two conversions at a time and judge them by memory, not CPU.
- In debug logs, a cut's frame is the number of `objects:` rows before it, minus one.
