# Measurements

Records behind the Measures in `.xp/milestones.md`. Append rows; never rewrite
one. The repository is public, so clips get generic names.

## framing.tsv

- `kind`: the type of footage, such as interview, news, dance or music
- `tuned`: `yes` if the clip was used to develop or check a framing change
- `missed`: delivered frames where the main subject’s face (or body when
  the face is hidden) is mostly outside the crop, or where a stacked pane shows
  a duplicate subject or background
- `wall_seconds`: `total_wall_s` from the run's `metrics.json`

Re-measure the three tuned clips together on one date, one after another, on the
same machine. Each is a 20-second 1080p excerpt run with `--device coreml
--object face --use-stack-crop --headless`.

The first three rows are single runs at `c770de8` on an Apple Silicon Mac. `missed`
counts frames that fell out of the stacked layout, found by the black band above
a boxed crop, plus a look at one frame per clip.

The six unseen rows are the v0.2.0 baseline. The reviewer judged five samples
per second by eye using the rule above and scaled the judgments to delivered
frames. Detection time rose from about 11 to 19 ms per frame during collection
for an unknown reason, so the recorded wall times cannot serve as a speed baseline.

The 2026-12-22 rows are the same six excerpts at `ad3e617`, now `tuned` because
they checked that change. The judge viewed every sample whose picture differed
from v0.2.0 and carried the other judgments over. The concert gained about 36
frames. The street protest lost about 35, mostly to a split layout that is now
held while its faces are undetected and shows nearly the same view twice.

The later 2026-12-22 `news-street-protest` row is at `a1297c0`, which replaces
that repeated split with one crop. Its crops differ from v0.3.0 only on those 42
frames. Of these, about 10 still count as missed, because the nearest face leaves
the held crop.

The three unseen rows added with it were chosen before any output was viewed, and
their crops are identical at v0.3.0 and `a1297c0`. `news-map-street` opens with 12
seconds of a map whose labels the crop cuts; the rule counts people, so none of
that is missed. With `--keep-text` the whole map is letterboxed and no label is cut. `studio-dancer-floor` is a different passage of the `studio-dancer`
source, so it says little about other dance footage. Wall times are serial runs.

All 32 local clips were also converted with `--keep-text` at both versions. The
same 42 frames change and no others.

The 2026-12-23 rows are at `b304816`, which follows a person through a lost face.
Five samples per second were judged by eye. The same samples of 0.5.0 score:

| Clips | 0.5.0 | `b304816` |
| --- | --- | --- |
| Seven unseen passages | 51 | 51 |
| Thirteen tuned passages | 616 | 334 |

So the gain is not yet shown on unseen footage. Most of it comes from passages
where a performer turns away from the camera. `concert-two-guitars` accounts for 160 of it. Its
2026-12-22 row says 10, but a pane that showed only the crowd was accepted then
and counts as missed here, which puts 0.5.0 at 170. `music-fresh-a` to `-d` were
chosen as unseen but shaped the quarter-second rule, so they are `tuned`.

`news-fresh-d` got worse, from 35 to 45: the crop leaves a man facing away for a
passer-by who shows a face. In `news-street-protest` one man is still lost
for about 15 frames, as in 0.5.0. Five of these passages were also converted with `--no-follow`
and matched 0.5.0. With `--keep-text` every clip changes on the same
frames, except one where a letterboxed shot hides part of the change. Other work was
running on the machine, so the wall times are not a speed baseline, and the interview
clips were not measured again.

## captions.tsv

Run `sh .githooks/check.sh release` from the repository root. The caption suite
repeats all six milestone cases on every release run. It measures the black
bands, pane contents and seam in the decoded crop, then measures caption
foreground in the delivered picture against the crop and a direct SRT burn.

The 2026-12-21 rows come from the synthetic Single, Resize, three seam heights
and box–split–box deliveries. Representative frames on both sides of each
layout change were inspected, along with the multiline italic cue and the
24-word wrapped cue. A separate local sample showed the move between the
bottom border and the seam on untuned footage.

After a green release run, append one dated row per verified layout to
`captions.tsv`. The columns are `date`, `layout` and `placed` (`yes` or `no`).
The milestone uses the latest row for each layout.

## graphics.tsv

The graphics milestone uses the last appended row for tuned footage and the
last for unseen footage. The lead measures the shipped binary and adds its
rows, including news footage outside the development study.

| Column | Meaning |
| --- | --- |
| `date` | Measurement date |
| `version` | Version of Land2Port measured |
| `tuned` | `yes` for footage used to develop the rule, `no` for unseen footage |
| `graphics` | Samples judged to be full-frame graphics whose text should stay whole |
| `kept` | Graphic samples delivered letterboxed |
| `scenes` | Samples judged to be ordinary scenes |
| `letterboxed` | Ordinary scene samples delivered letterboxed |

The 0.3.0 row applies its text rule to single frames. Later rows read the layout
the converter delivered. Unseen samples are shots the previous version
letterboxed, labelled by eye before the new build was scored, so they cannot show
graphics that both versions miss.

## subtitles.tsv

Append one row per version and cohort. Count whole shots with effective
`--keep-text`. The milestone uses the last appended row for each cohort.

| Column | Meaning |
| --- | --- |
| `date` | Measurement date |
| `version` | Version of the binary |
| `tuned` | `yes` for footage used to develop the rule, `no` for unseen footage |
| `subtitled` | Shots with burned-in subtitles |
| `kept` | Subtitled shots letterboxed from the cut through the last frame, apart from stretches of more than 15 seconds without subtitles |
| `plain` | Shots expected to stay cropped, including straps over a subject |
| `letterboxed` | Plain shots wrongly letterboxed |

The 2026-12-22 rows count shots between detected cuts in 19 clips. Shots without
subtitles that 0.4.0 already letterboxed, at least in part, as graphics are left
out. The unseen clips contain no subtitles, so they test only false letterboxing.
No unseen footage tests missed subtitles yet. The 0.5.0 rows were counted on
builds made before the release; the last change to the rule, for plain shots of
under a second, was checked on the passage that needed it.
