# Milestones

Each Measure is one shell line run from the repository root. It reads committed
records and never converts a video.

## Attention stays in the frame
Goal: "Convert a landscape video to a portrait video while maintaining as much of the most important content of each frame. Important meaning where your attention naturally goes, which in most cases are the faces on the screen." And: "the number of potential videos is infinite, so overfitting on a select few videos is dangerous." (2026-12-21)
Input: docs/measurements/framing.tsv; docs/measurements/README.md defines the columns.
Measure: python3 -c 'import csv; r=list(csv.DictReader(open("docs/measurements/framing.tsv"),delimiter="\t")); l={x["clip"]:x for x in r}.values(); f=lambda t:"%d of %d" % tuple(sum(int(x[k]) for x in l if x["tuned"]==t) for k in ("missed","frames")); u=sorted({"news","dance","music"}-{x["kind"] for x in l if x["tuned"]=="no"}); print("frames missed: unseen footage "+f("no")+"; tuned footage "+f("yes")+"; no unseen reading for: "+(", ".join(u) or "none"))'
Candidates: first readings for news, dance and music; a real-face clip in the acceptance suite; compare newer face models; subjects without faces, such as distant dancers and instruments; shot-level tracking instead of per-frame decisions.

## Conversion takes less time
Goal: "I'm wondering what we can improve. I'm thinking of both performance, and functionality." (2026-12-21) Same footage, same framing, less waiting.
Input: the same file, tuned interview clips only, so the cohort stays fixed.
Measure: python3 -c 'import csv; r=list(csv.DictReader(open("docs/measurements/framing.tsv"),delimiter="\t")); g=lambda d:(lambda l:1000*sum(float(x["wall_seconds"]) for x in l)/sum(int(x["frames"]) for x in l))([x for x in r if x["date"]==d and x["tuned"]=="yes" and x["kind"]=="interview"]); d=sorted({x["date"] for x in r if x["tuned"]=="yes" and x["kind"]=="interview"}); print("CoreML seconds per 1000 frames = %.1f (%s)" % (g(d[-1]),d[-1])+("; trend %+.1f" % (g(d[-1])-g(d[-2])) if len(d)>1 else ""))'
Candidates: measure rendering and inference separately before changing how often detection runs; thumbnail resize cost in cut detection.

## Captions sit where the layout leaves room
Goal: "properly locate the captions when generated ... so the split captions can be located at the split, sort of in the middle of the screen, and the box captions remain located at the bottom where the border is." (2026-12-21)
Input: docs/measurements/captions.tsv, header date, layout, placed (yes/no), read from decoded output. The latest row per layout counts.
Measure: python3 -c 'import csv,os; p="docs/measurements/captions.tsv"; r=list(csv.DictReader(open(p),delimiter="\t")) if os.path.exists(p) else []; l={x["layout"]:x["placed"] for x in r}; w=("single","resize","split-8-8","split-6-10","split-10-6","cue-across-change"); m=[k for k in w if l.get(k)!="yes"]; print("distance=%d of %d layouts without verified placement: %s" % (len(m),len(w),", ".join(m) or "none"))'
Candidates: caption styles chosen by the caller, such as font, size, colour and word highlighting, once placement works; side margins that clear the buttons short-video apps draw.

## Text stays whole when it is the point

Goal: "better at keeping text, but only when it should" (2026-12-22)

Measure: python3 -c 'import csv; r=list(csv.DictReader(open("docs/measurements/graphics.tsv"),delimiter="\t")); f=lambda x: "graphics lost %d of %s, scenes wrongly letterboxed %s of %s (%s)" % (int(x["graphics"])-int(x["kept"]),x["graphics"],x["letterboxed"],x["scenes"],x["version"]); g=lambda t: f([x for x in r if x["tuned"]==t][-1]) if any(x["tuned"]==t for x in r) else "none"; print("unseen footage: "+g("no")+"; tuned footage: "+g("yes")); r=list(csv.DictReader(open("docs/measurements/subtitles.tsv"),delimiter="\t")); latest={x["tuned"]:x for x in r}; f=lambda x: "subtitled shots cropped %d of %s, plain shots wrongly letterboxed %s of %s (%s)" % (int(x["subtitled"])-int(x["kept"]),x["subtitled"],x["letterboxed"],x["plain"],x["version"]); print("subtitles, unseen footage: "+(f(latest["no"]) if "no" in latest else "none")+"; tuned footage: "+(f(latest["yes"]) if "yes" in latest else "none"))'
