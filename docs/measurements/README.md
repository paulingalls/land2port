# Measurements

Records behind the Measures in `.xp/milestones.md`. Append rows; never rewrite
one. The repository is public, so clips get generic names.

## framing.tsv

- `kind`: the type of footage, such as interview, news, dance or music
- `tuned`: `yes` if the clip was used to develop or check a framing change
- `missed`: delivered frames that crop out a subject a viewer would follow
- `wall_seconds`: `total_wall_s` from the run's `metrics.json`

Re-measure the three tuned clips together on one date, one after another, on the
same machine. Each is a 20-second 1080p excerpt run with `--device coreml
--object face --use-stack-crop --headless`.

The 2026-12-21 rows are single runs at `c770de8` on an Apple Silicon Mac. `missed`
counts frames that fell out of the stacked layout, found by the black band above
a boxed crop, plus a look at one frame per clip.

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
