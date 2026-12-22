"""Verify caller-authored ASS at the release CLI and decoded output boundary."""

from concurrent.futures import ThreadPoolExecutor
from fractions import Fraction
from pathlib import Path
import re
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from captions import (
    assert_audio_clock, assert_video_clock, command, decoded_frames, delivery,
    fixture, run_cli, slate_source,
)
from caption_frames import HEIGHT, WIDTH, picture_layout, portrait_source, styled_ink

FORMAT = "Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"
STYLE = "Default,{font},83,&H00FFFF00,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,7,40,40,75,1"
HEADER = """[Script Info]
ScriptType: v4.00+
PlayResX: 1080
PlayResY: 1920
WrapStyle: 2

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: {style}

[Events]
Format: {format}
"""
PHRASE = r"BRIGHT {\fs53}sky{\fs83} TODAY"


def stamp(cs):
    return f"0:{cs // 6000:02}:{cs // 100 % 60:02}.{cs % 100:02}"


def document(font, cues=((0, 600, PHRASE),)):
    return HEADER.format(style=STYLE.format(font=font), format=FORMAT) + "".join(
        f"Dialogue: 0,{stamp(start)},{stamp(end)},Default,,0,0,0,,{text}\n"
        for start, end, text in cues
    )


def installed_font(root):
    probe = root / "font.ass"
    for family, postscript in (
        ("Arial", "ArialMT"), ("DejaVu Sans", "DejaVuSans"),
        ("Liberation Sans", "LiberationSans"),
    ):
        probe.write_text(document(family, [(0, 100, "FONT")]))
        result = subprocess.run(
            ["ffmpeg", "-v", "verbose", "-f", "lavfi", "-i", "color=s=64x64",
             "-vf", f"subtitles={probe}", "-frames:v", "1", "-f", "null", "-"],
            check=True, capture_output=True, text=True,
        )
        if re.search(rf"fontselect: \({family}, [^\n]+, {postscript}$", result.stderr, re.M):
            return family
    raise AssertionError("No installed ASS test font selected by libass")


def reference(clean, ass, attempt):
    output = attempt / "reference.mp4"
    command(
        "ffmpeg", "-v", "error", "-i", clean, "-vf", f"subtitles={ass}",
        "-fps_mode", "passthrough", "-enc_time_base:v", "demux", "-bf", "0", output,
    )
    return decoded_frames(output)


def origin(mask):
    return min(x for x, _ in mask), min(y for _, y in mask)


def compare_ink(actual, expected, seam):
    assert actual and expected, (len(actual), len(expected))
    x, y = origin(actual)
    ref_x, ref_y = origin(expected)
    if seam is None:
        assert abs(x - ref_x) <= 1 and abs(y - ref_y) <= 1, ((x, y), (ref_x, ref_y))
    else:
        right = max(column for column, _ in actual)
        assert abs((x + right) / 2 - WIDTH / 2) <= WIDTH * 0.02, (x, right)
        bottom = max(row for _, row in actual)
        assert abs((y + bottom) / 2 - seam) <= HEIGHT * 0.02, (y, bottom, seam)
    # Chroma subsampling can shift a saturated glyph edge by one pixel.
    matching = sum(
        any(expected.get((px - x + ref_x + dx, py - y + ref_y + dy)) == color
            for dx in (-1, 0, 1) for dy in (-1, 0, 1))
        for (px, py), color in actual.items()
    )
    assert matching >= 0.90 * len(actual), (matching, len(actual))
    assert 0.88 <= len(actual) / len(expected) <= 1.12, (len(actual), len(expected))
    assert set(actual.values()) == set(expected.values())


def rendered(root, name, source, content, layouts, *, oracle=None, audio=False,
             flags=(), continuous=None, highlight=False):
    ass = root / f"editor's cue: {name}.ASS"
    ass.write_text(content)
    original = root / f"{name}-oracle.ass"
    original.write_text(content if oracle is None else oracle)
    attempt = root / name
    output = delivery(source, ass, attempt, flags=flags, extension="ass")
    times, end = assert_video_clock(source, output, exact=True)
    if audio:
        assert_audio_clock(source, output, end)
    run, = (attempt / "runs").iterdir()
    clean = run / "processed_video.mp4"
    frames, before, native = decoded_frames(output), decoded_frames(clean), reference(clean, original, attempt)
    assert len(frames) == len(before) == len(native) == len(times)
    placements = [picture_layout(frame) for frame in before]
    transitions = [layout for i, (layout, _, _) in enumerate(placements)
                   if i == 0 or layout != placements[i - 1][0]]
    assert transitions == layouts, (name, transitions, layouts)
    seen, fixed_origins, colors = False, {}, set()
    for i, (frame, base, expected, (layout, _, seam), time) in enumerate(
        zip(frames, before, native, placements, times)
    ):
        try:
            target = styled_ink(expected)
            mask = target if frame == expected else styled_ink(frame)
            if len(layouts) == 1 and seam is None:
                assert frame == expected, "boxed frame differs from native ASS burn"
            elif target:
                # A changed caption later in a GOP can affect earlier decoded pixels.
                compare_ink(mask, target, seam)
            else:
                assert not mask, "caption appeared in a gap"
            if continuous:
                near_edge = any(0 <= time - edge <= Fraction(1, 1000)
                                for span in continuous for edge in span if edge)
                if not near_edge:
                    assert bool(mask) == any(start <= time < end for start, end in continuous)
            if mask:
                seen = True
                colors.update(mask.values())
                x, y = origin(mask)
                old_x, old_y = fixed_origins.setdefault(layout, (x, y))
                assert abs(x - old_x) <= 1 and abs(y - old_y) <= 1, ((x, y), (old_x, old_y))
            assert not styled_ink(base), "fixture has caption-colored pixels"
        except AssertionError as error:
            raise AssertionError(f"{name} frame {i} at {time} ({layout}): {error}") from error
    assert seen
    if highlight:
        assert colors == {"cyan", "red"}, colors


def reject(root, name, source, content, diagnostic, line=None):
    path = root / f"{name}.ass"
    path.write_text(content)
    result, output, runs = run_cli(source, path, root / name)
    assert result.returncode != 0 and str(path) in result.stderr, result.stderr
    assert diagnostic in result.stderr, result.stderr
    if line:
        assert f"line {line}" in result.stderr, result.stderr
    assert not output.exists() and not list(runs.rglob("*.mp4"))


def rejection_cases(root, source, valid):
    cue = valid.splitlines()[-1]
    variants = [
        ("missing-x", valid.replace("PlayResX: 1080\n", ""), "PlayResX", None),
        ("missing-y", valid.replace("PlayResY: 1920\n", ""), "PlayResY", None),
        ("invalid-y", valid.replace("1920", "0"), "PlayResY", "PlayResY"),
        ("bad-x", valid.replace("1080", "bad"), "PlayResX", "PlayResX"),
        ("missing-events", valid.split("[Events]")[0], "[Events]", None),
        ("no-dialogue", valid.replace(cue, ""), "no readable Dialogue", None),
        ("invalid-time", valid.replace("0:00:06.00", "not-time"), "invalid ASS time", "Dialogue:"),
        ("malformed-separators", valid.replace("0:00:06.00", "0.00:06:00"), "invalid ASS time", "Dialogue:"),
        ("truncated", valid.replace(cue, "Dialogue: 0"), "incomplete ASS dialogue", "Dialogue:"),
        ("unknown-style", valid.replace(",Default,", ",Absent,"), "Absent", "Dialogue:"),
        ("overlap", valid + cue.replace("0:00:00.00", "0:00:05.98") + "\n", "overlap", cue.replace("0:00:00.00", "0:00:05.98")),
        ("section-after", valid + "[Script Info]\n", "after [Events]", "[Script Info]"),
        ("effect", valid.replace("0,,BRIGHT", "0,Scroll up,BRIGHT"), "Effect", "Dialogue:"),
        ("style-reset", valid.replace("BRIGHT", r"{\rAbsent}BRIGHT"), "Absent", "Dialogue:"),
    ]
    for tag in ("pos", "move", "an", "a", "org", "clip", "iclip", "p", "t", "fad", "fade", "k", "K", "kf", "ko"):
        variants.append((f"tag-{tag}-{'upper' if tag.isupper() else 'lower'}",
                         valid.replace("BRIGHT", rf"{{\{tag}1}}BRIGHT"), rf"\{tag}", "Dialogue:"))
    variants.append(("spaced-tag", valid.replace("BRIGHT", r"{ignored\ pos(4,5)}BRIGHT"), r"\pos", "Dialogue:"))
    for name, content, message, prefix in variants:
        line = max((i for i, text in enumerate(content.splitlines(), 1)
                    if prefix and text.startswith(prefix)), default=None)
        try:
            reject(root, name, source, content, message, line)
        except AssertionError as error:
            yield f"{name}: {error}"


def blank(root, source, name, content):
    ass = root / f"{name}.ass"
    ass.write_bytes(content)
    output = delivery(source, ass, root / name, extension="ass")
    run, = (root / name / "runs").iterdir()
    assert decoded_frames(output) == decoded_frames(run / "processed_video.mp4")
    assert_audio_clock(source, output, assert_video_clock(source, output)[1])
    assert not (run / "positioned-captions.ass").exists()
    assert not (run / "captioned_video.mp4").exists()


def highlighted_cues(cut):
    # The cut falls inside a 2 cs event, and its first frame samples the second half.
    # Earlier 1 cs events can pass between frames, but their complete phrase must
    # still be present on every frame.
    edges = [0, 23, 24, 26, 27, 29, 30, cut - 1, cut + 1, cut + 2, cut + 4, 135]
    spans = list(zip(edges, edges[1:])) + [(175, 186), (188, 200)]
    colors = (PHRASE.replace("BRIGHT", r"{\1c&H0000FF&}BRIGHT{\1c}"),
              PHRASE.replace("sky", r"{\1c&H0000FF&}sky{\1c}"))
    return [(start, end, colors[i % 2]) for i, (start, end) in enumerate(spans)]


def main(root, selected):
    font = installed_font(root)
    valid = document(font)
    one = portrait_source(root, "one", [(120, 65)])
    two = portrait_source(root, "two", [(120, 65), (520, 65)], checker=True)
    low = portrait_source(root, "three-low", [(104, 56), (320, 60), (536, 68)])
    high = portrait_source(root, "three-high", [(104, 68), (320, 60), (536, 56)])
    single = fixture(root, "single", [(one, 12)])
    resize = fixture(root, "resize", [(slate_source(root), 12)])
    irregular = fixture(root, "irregular", [(one, 10), (two, 3), (one, 9)])
    undecodable = root / "invalid.mov"
    undecodable.touch()

    cases = []
    def case(name, source, content, layouts, **options):
        cases.append((name, lambda: rendered(root, name, source, content, layouts, **options)))

    case("boxed", single, valid, ["single"])
    case("resize", resize, valid, ["resize"], flags=("--keep-text",))
    for label, image in (("split-6-10", low), ("split-10-6", high)):
        case(label, fixture(root, label, [(image, 6)]), valid, [label],
             flags=("--smooth-duration", "0", "--scale", "n"))
    for rate in (24, 30, 60):
        label = f"word-events-{rate}"
        source = fixture(root, label, [(one, rate + 1), (two, rate - 1)], rate=rate)
        case(label, source, document(font, highlighted_cues((rate + 1) * 100 // rate)), ["single", "split-8-8"],
             flags=("--smooth-duration", "0"), highlight=True,
             continuous=[(0, Fraction(135, 100)), (Fraction(175, 100), Fraction(186, 100)),
                         (Fraction(188, 100), 2)])
    for mode, flags in (("history", ()), ("simple", ("--use-simple-smoothing",)),
                        ("zero", ("--smooth-duration", "0"))):
        case(f"clock-{mode}", irregular, valid, ["single", "split-8-8", "single"], flags=flags, audio=True)
    # libass moves the later cue only if a frame, here at 0.5 s, samples the overlap.
    overlap = [(50, 400, PHRASE), (0, 51, PHRASE), (20, 20, "OMITTED")]
    case("clipped", single, document(font, overlap), ["single"],
         oracle=document(font, [(0, 50, PHRASE), (50, 400, PHRASE)]))
    allowed = valid.replace("BRIGHT", rf"{{\alpha&H00&\1a&H00&\2a&H00&\pbo0\fn{font}}}BRIGHT")
    case("allowed-tags", single, allowed, ["single"])
    with_comma = valid.replace("BRIGHT", "BRIGHT,").replace(",,0,0,0,,", ",,90,60,150,,")
    reordered = with_comma.replace("Layer, Start, End,", "Start, Layer, End,").replace(
        "Dialogue: 0,0:00:00.00,", "Dialogue: 0:00:00.00,0,").replace(
        "MarginL, MarginR, MarginV", "MarginV, MarginL, MarginR").replace(",,90,60,150,,", ",,150,90,60,,")
    case("reordered", single, reordered, ["single"], oracle=with_comma)
    # Another installed font may supply the first glyph; none supplies the second.
    case("missing-glyph", single, valid.replace("TODAY", "TODAY \u4e2d\U0010fffd"), ["single"])
    if sys.platform == "darwin":
        case("full-font-name", single, document("Arial Bold"), ["single"])
        case("macintosh-name", single, document("Helvetica Neue"), ["single"])
        mixed = document("Helvetica Neue", [(0, 100, PHRASE + r"{\fnHelvetica Neue Bold} WORD")])
        cases.append(("font-selection-order", lambda: reject(
            root, "font-selection-order", single, mixed, "Helvetica Neue Bold")))
    cases.extend((name, lambda name=name, content=content: blank(root, single, name, content))
                 for name, content in [("empty", b""), ("whitespace", b"\xef\xbb\xbf \t\r\n")])

    short = fixture(root, "short", [(one, 6)], rate=6)
    missing = "Land2PortMissingFont92841"
    unused = valid.replace("[Events]", "Style: " + STYLE.format(font=missing).replace("Default,", "Unused,") + "\n[Events]")
    for name, content in [
        ("missing-font", document(missing, [(0, 100, PHRASE)])),
        ("unused-font", unused),
        ("late-inline-font", document(font, [(0, 100, PHRASE), (500, 600, rf"{{\fn{missing}}}LATE")])),
        ("inactive-inline-font", document(
            font, [(0, 100, PHRASE), (500, 500, rf"{{\fn{missing}}}OMITTED")])),
    ]:
        cases.append((name, lambda name=name, content=content: reject(root, name, short, content, missing)))

    def run(entry):
        name, check = entry
        try:
            check()
        except AssertionError as error:
            return f"{name}: {error}"

    if selected:
        assert selected <= {name for name, _ in cases}, selected
        cases = [entry for entry in cases if entry[0] in selected]
    with ThreadPoolExecutor(max_workers=2) as workers:
        failures = [error for error in workers.map(run, cases) if error]
    if not selected:
        failures.extend(rejection_cases(root, undecodable, valid))
    assert not failures, "\n".join(failures)


if __name__ == "__main__":
    selected = set(sys.argv[1:])
    with tempfile.TemporaryDirectory() as directory:
        main(Path(directory), selected)
    if selected:
        print("Verified styled ASS cases", ", ".join(sorted(selected)))
    else:
        print("Verified styled ASS delivery, clocks, seams, word colors, blank files, and startup errors")
