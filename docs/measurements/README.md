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

Not recorded yet. Columns: `date`, `layout`, `placed` (`yes` or `no`), read from
decoded output.
