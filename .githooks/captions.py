"""Exercise local captions and subject placement through the release CLI."""

import json
import os
import struct
import subprocess
import tempfile
import sys
from fractions import Fraction
from pathlib import Path

sys.dont_write_bytecode = True
from caption_frames import HEIGHT, WIDTH, assert_caption, bands, foreground, picture_layout
SAMPLE_RATE = 48_000
CUE_START, CUE_END = Fraction(3, 10), Fraction(9, 10)
SRT = b"1\n00:00:00,300 --> 00:00:00,900\nLOCAL CAPTION\n"


def face_pixel(x, y, faces, checker):
    if checker:
        color = (20, 60, 30) if (x // 40 + y // 40) % 2 else (150, 170, 90)
    else:
        ramp = (y - 145) // 14
        color = (96 + ramp, 110 + ramp, 120 + ramp)
    for center_x, radius in faces:
        horizontal = (x - center_x) / radius
        vertical = (y - 145) / radius
        if abs(horizontal) < 1.5 and 1.05 + 0.25 * horizontal**2 < vertical < 3:
            color = (40, 50, 90)
        if abs(horizontal) < 0.38 and 0.8 < vertical < 1.4:
            color = (190, 140, 115)
        head = (horizontal / 0.78)**2 + (vertical / 1.05)**2
        hair = (horizontal / 0.9)**2 + ((vertical + 0.15) / 1.12)**2
        if hair < 1 and vertical < 0.1:
            color = (45, 30, 22)
        if head < 1 and vertical > -0.62 + 0.25 * horizontal**2:
            shade = 1 - 0.35 * max(0, horizontal * 0.7 + vertical * 0.3) - 0.15 * head
            color = tuple(int(channel * shade) for channel in (224, 172, 142))
            for eye_center in (-0.32, 0.32):
                eye_x = horizontal - eye_center
                eye_y = vertical + 0.12
                if (eye_x / 0.17)**2 + (eye_y / 0.085)**2 < 1:
                    color = (240, 238, 235)
                if (eye_x / 0.075)**2 + (eye_y / 0.08)**2 < 1:
                    color = (35, 25, 20)
                if abs(eye_x) < 0.2 and abs(vertical + 0.32 - 0.25 * eye_x**2) < 0.035:
                    color = (50, 34, 26)
            if 0 < horizontal < 0.11 * (vertical + 0.15) / 0.5 + 0.02 and -0.05 < vertical < 0.32:
                color = tuple(int(channel * 0.86) for channel in color)
            if (horizontal / 0.13)**2 + ((vertical - 0.33) / 0.05)**2 < 1:
                color = (165, 110, 92)
            if (horizontal / 0.27)**2 + ((vertical - 0.58) / 0.075)**2 < 1:
                color = (176, 72, 72)
            if abs(horizontal) < 0.25 and abs(vertical - 0.58) < 0.012:
                color = (95, 35, 38)
    return color


def command(*args):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, timeout=120).stdout


def portrait_source(directory, name, faces, *, checker=False):
    image = directory / f"{name}.ppm"
    rgb = bytearray()
    for y in range(360):
        for x in range(640):
            rgb.extend(face_pixel(x, y, faces, checker))
    image.write_bytes(b"P6\n640 360\n255\n" + rgb)
    return image


def slate_source(directory):
    image = directory / "slate.ppm"
    command(
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=gray:s=640x360",
        "-vf", "drawtext=font=Arial:text=LOCAL NEWS REPORT:fontsize=44:fontcolor=white:x=40:y=140",
        "-frames:v", "1", image,
    )
    return image


def fixture(directory, name, shots, *, fast=False):
    source = directory / f"{name}.mov"
    sequence = directory / f"{name}-frames"
    sequence.mkdir()
    index = 0
    for image, count in shots:
        for _ in range(count):
            (sequence / f"{index:03d}.ppm").symlink_to(image)
            index += 1
    rate = "60" if fast else "6"
    pts = r"if(gte(N\,2)\,N+108\,N)" if fast else r"PTS+12+2*gte(N\,6)+3*gte(N\,11)"
    audio = "anull" if fast else "adelay=500:all=1,asetpts=PTS+2.25/TB"
    command(
        "ffmpeg", "-v", "error", "-framerate", rate, "-i", sequence / "%03d.ppm",
        "-f", "lavfi", "-i", "sine=sample_rate=48000:duration=1",
        "-vf", f"setpts={pts}", "-af", audio, "-fps_mode", "passthrough",
        "-c:v", "libx264", "-bf", "3", "-video_track_timescale", "15360",
        "-pix_fmt", "yuv420p", "-c:a", "pcm_s16le", source,
    )
    return source


def run_cli(source, srt, attempt, *, device="cpu:0", stack=True, flags=()):
    attempt.mkdir()
    output, runs = attempt / "delivered.mp4", attempt / "runs"
    env = os.environ.copy()
    env.pop("OPENAI_API_KEY", None)
    env["LAND2PORT_RUNS_DIR"] = str(runs)
    # Without --quiet, cargo echoes the arguments to stderr and hides a missing path.
    cli = [
        "cargo", "run", "--quiet", "--locked", "--release", "--",
        "--headless",
        "--device", device, "--object", "face", "--object-prob-threshold", "0.4",
        "--source", str(source), "--captions-file", str(srt),
        "--output-filepath", str(output),
    ]
    cli.extend(flags)
    if stack:
        cli.append("--use-stack-crop")
    result = subprocess.run(cli, env=env, capture_output=True, text=True, timeout=180)
    return result, output, runs


def probe(path, stream, entries):
    return json.loads(command(
        "ffprobe", "-v", "error", "-select_streams", stream,
        "-show_entries", entries, "-of", "json", path,
    ))


def video_clock(path):
    data = probe(
        path, "v:0",
        "stream=time_base,start_pts,duration_ts,width,height:frame=best_effort_timestamp,duration",
    )
    stream = data["streams"][0]
    tick = Fraction(stream["time_base"])
    frames = data["frames"]
    times = [int(frame["best_effort_timestamp"]) * tick for frame in frames]
    return stream, tick, times, int(frames[-1]["duration"]) * tick


def audio_bounds(path):
    stream, = probe(path, "a:0", "stream=time_base,start_pts,duration_ts")["streams"]
    tick = Fraction(stream["time_base"])
    start = int(stream["start_pts"])
    return start * tick, (start + int(stream["duration_ts"])) * tick


def decoded_frames(output):
    stream, = probe(output, "v:0", "stream=width,height")["streams"]
    assert (stream["width"], stream["height"]) == (WIDTH, HEIGHT), stream
    rgb = command(
        "ffmpeg", "-v", "error", "-i", output, "-map", "0:v:0",
        "-fps_mode", "passthrough", "-pix_fmt", "rgb24", "-f", "rawvideo", "-",
    )
    frame_size = WIDTH * HEIGHT * 3
    assert rgb and len(rgb) % frame_size == 0, len(rgb)
    return [rgb[offset:offset + frame_size] for offset in range(0, len(rgb), frame_size)]


def caption_pixels(frame):
    lower_quarter = frame[WIDTH * (HEIGHT * 3 // 4) * 3:]
    return sum(
        min(red, green, blue) > 210
        for red, green, blue in zip(lower_quarter[::3], lower_quarter[1::3], lower_quarter[2::3])
    )


def assert_face(frame, top, bottom):
    # Skin and pale eyes cluster together near the center of each layout row.
    skin_count = 0
    eye_rows = []
    skin_rows = []
    for y in range(top, bottom):
        row = frame[y * WIDTH * 3:(y + 1) * WIDTH * 3]
        skin = eyes = 0
        for red, green, blue in zip(row[::3], row[1::3], row[2::3]):
            skin += red > 140 and red - green > 28 and green - blue > 12
            eyes += min(red, green, blue) > 185
        skin_count += skin
        if skin > 20:
            skin_rows.append(y)
        if eyes >= 4:
            eye_rows.append(y)
    assert skin_count > 1500 and skin_rows, f"Missing face skin in rows {top}:{bottom}"
    center = (skin_rows[0] + skin_rows[-1]) / 2
    assert top + (bottom - top) / 4 < center < bottom - (bottom - top) / 4, center
    assert any(skin_rows[0] < y < center for y in eye_rows), f"Missing eyes in rows {top}:{bottom}"


def delivery(source, srt, attempt, **options):
    result, output, runs = run_cli(source, srt, attempt, **options)
    assert result.returncode == 0, f"Exit {result.returncode}\n{result.stderr}"
    run, = runs.iterdir()
    assert (run / "transcript.srt").read_bytes() == srt.read_bytes()
    assert not list(run.rglob("*.mp3")), f"Upload audio found under {run}"
    return output


def assert_video_clock(source, output, *, exact=False):
    _, source_tick, source_times, source_tail = video_clock(source)
    stream, output_tick, times, tail = video_clock(output)
    expected = [time - source_times[0] for time in source_times]
    tolerance = 0 if exact else max(source_tick, output_tick)
    expected_end = expected[-1] + source_tail
    assert len(times) == len(expected), times
    assert all(abs(a - b) <= tolerance for a, b in zip(times, expected)), (times, expected)
    assert abs(tail - source_tail) <= tolerance, (tail, source_tail)
    stream_end = (int(stream["start_pts"]) + int(stream["duration_ts"])) * output_tick
    assert abs(stream_end - expected_end) <= tolerance, (stream_end, expected_end)

    return expected, expected_end


def assert_audio_clock(source, output, expected_end):
    _, _, source_times, _ = video_clock(source)
    pcm = command(
        "ffmpeg", "-v", "error", "-i", output, "-map", "0:a:0",
        "-ac", "1", "-ar", str(SAMPLE_RATE), "-f", "s16le", "-",
    )
    onset = next(
        (index / SAMPLE_RATE for index, (sample,) in enumerate(struct.iter_unpack("<h", pcm))
         if abs(sample) > 600), None,
    )
    audio_start, audio_end = audio_bounds(output)
    assert onset is not None and abs(audio_start + onset - 0.75) < 0.002, (audio_start, onset)
    _, source_audio_end = audio_bounds(source)
    expected_audio_end = min(source_audio_end - source_times[0], expected_end)
    assert abs(audio_end - expected_audio_end) <= Fraction(1024, SAMPLE_RATE), (
        audio_end, expected_audio_end,
    )


def srt_time(milliseconds):
    seconds, millis = divmod(milliseconds, 1000)
    minutes, second = divmod(seconds, 60)
    hour, minute = divmod(minutes, 60)
    return f"{hour:02}:{minute:02}:{second:02},{millis:03}"


def reference_frames(clean, srt, directory):
    # Burn the original SRT with the production defaults as the glyph oracle.
    reference = directory / "reference.mp4"
    command(
        "ffmpeg", "-v", "error", "-i", clean,
        "-vf", f"subtitles={srt}:force_style='FontName=Arial,FontSize=8,"
        "PrimaryColour=&HFFFFFF,Alignment=2,MarginV=20,OutlineColour=&H000000,"
        "Outline=1,BorderStyle=1'",
        "-fps_mode", "passthrough", "-enc_time_base:v", "demux", "-bf", "0", reference,
    )
    return decoded_frames(reference)


def placement_delivery(source, root, name, expected_layouts, *, cue=SRT, lines=1,
                       flags=(), exact=False, audio=False):
    requested = root / f"{name}.srt"
    original = root / ("editor's cue: local.srt" if name == "single" else requested.name)
    original.write_bytes(cue)
    if original != requested:
        requested.write_bytes(cue)
    attempt = root / name
    output = delivery(source, original, attempt, flags=flags)
    expected_times, end = assert_video_clock(source, output, exact=exact)
    if audio:
        assert_audio_clock(source, output, end)
    run, = (attempt / "runs").iterdir()
    clean = run / "processed_video.mp4"
    frames = decoded_frames(output)
    uncaptained = decoded_frames(clean)
    reference = reference_frames(clean, requested, attempt)
    assert len(frames) == len(uncaptained) == len(reference) == len(expected_times)

    layouts = [picture_layout(frame) for frame in uncaptained]
    transitions = [layout[0] for index, layout in enumerate(layouts)
                   if index == 0 or layout[0] != layouts[index - 1][0]]
    assert transitions == expected_layouts, (name, transitions, expected_layouts)
    visible = []
    for index, (frame, before, original_frame, layout) in enumerate(
        zip(frames, uncaptained, reference, layouts)
    ):
        mask = foreground(frame, before)
        ref = foreground(original_frame, before)
        active = CUE_START <= expected_times[index] < CUE_END if cue == SRT else True
        visible.append(active)
        try:
            if active:
                line_count = lines
                if lines is None:
                    line_count = len(bands((y for _, y in ref), gap=2))
                    assert line_count >= 2, "24 words must wrap"
                assert_caption(mask, ref, layout, line_count)
            else:
                assert not mask and not ref, (len(mask), len(ref))
        except AssertionError as error:
            raise AssertionError(f"{name} frame {index} at {expected_times[index]}: {error}") from error
    assert any(visible)
    positioned = run / "positioned-captions.ass"
    assert positioned.is_file() and "[Events]" in positioned.read_text(), "missing positioned ASS"
    print(f"Verified {name} on {len(frames)} decoded frames", flush=True)


def continuous_cue(source, text="LOCAL CAPTION"):
    _, _, times, tail = video_clock(source)
    milliseconds = (times[-1] - times[0] + tail) * 1000
    end = -(-milliseconds.numerator // milliseconds.denominator)
    return f"1\n00:00:00,000 --> {srt_time(end)}\n{text}\n".encode()


def blank_delivery(source, root, name, content, *, split):
    srt = root / f"{name}.srt"
    srt.write_bytes(content)
    output = delivery(source, srt, root / name)
    run, = (root / name / "runs").iterdir()
    assert not (run / "positioned-captions.ass").exists()
    start, end = audio_bounds(output)
    assert end > start, (start, end)
    frames = decoded_frames(output)
    assert all(caption_pixels(frame) < 20 for frame in frames)
    if split:
        assert_face(frames[0], 0, HEIGHT // 2)
        assert_face(frames[0], HEIGHT // 2, HEIGHT)


def rejected(source, srt, attempt, *, missing=False):
    result, output, runs = run_cli(source, srt, attempt)
    assert result.returncode != 0 and str(srt) in result.stderr, (
        f"Exit {result.returncode}\n{result.stderr}"
    )
    assert not output.exists()
    if missing:
        assert not runs.exists(), list(runs.iterdir())
    else:
        assert "no readable SRT cue" in result.stderr, result.stderr
        assert not list(runs.rglob("*.mp4")), list(runs.rglob("*.mp4"))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        one = portrait_source(root, "one", [(120, 65)])
        two = portrait_source(root, "two", [(120, 65), (520, 65)])
        cut = portrait_source(root, "cut", [(120, 65), (520, 65)], checker=True)
        three_wide = [(104, 68), (320, 60), (536, 56)]
        three_narrow = [(104, 56), (320, 60), (536, 68)]
        single = fixture(root, "single", [(one, 12)])
        pair = fixture(root, "pair", [(two, 12)])
        resize = fixture(root, "resize", [(slate_source(root), 12)])
        low = fixture(root, "low", [(portrait_source(root, "low", three_narrow), 12)])
        high = fixture(root, "high", [(portrait_source(root, "high", three_wide), 12)])
        across = fixture(root, "across", [(one, 10), (two, 10), (one, 10)])
        brief = fixture(root, "brief", [(one, 10), (two, 3), (one, 9)])
        edited = fixture(root, "edited", [(one, 10), (cut, 3), (one, 9)])
        fast = fixture(root, "fast", [(one, 1), (two, 2), (one, 1)], fast=True)
        assert video_clock(fast)[2] == [Fraction(n, 60) for n in (0, 1, 110, 111)]
        words = "one calm morning we walked along the river and watched the light move over the water while birds sang softly in the tall trees"
        assert len(words.split()) == 24
        undecodable = root / "invalid.mov"
        undecodable.touch()

        def place(source, name, layouts, **options):
            def run():
                placement_delivery(source, root, name, layouts, **options)
            return run

        box_split_box = ["single", "split-8-8", "single"]
        cases = [
            ("single", place(single, "single", ["single"], audio=True)),
            ("resize", place(resize, "resize", ["resize"], flags=("--keep-text",))),
            ("split-8-8", place(pair, "split-8-8", ["split-8-8"])),
            ("split-6-10", place(low, "split-6-10", ["split-6-10"],
                                  cue=continuous_cue(low, "LOCAL, CAPTION\n<i>Italic line</i>"), lines=2,
                                  flags=("--smooth-duration", "0", "--scale", "n"))),
            ("split-10-6", place(high, "split-10-6", ["split-10-6"],
                                  cue=continuous_cue(high, words), lines=None,
                                  flags=("--smooth-duration", "0", "--scale", "n"))),
            ("cue-across-change", place(across, "cue-across-change", box_split_box,
                                        cue=continuous_cue(across))),
            ("60fps-change", place(fast, "60fps-change", box_split_box, cue=continuous_cue(fast),
                                   flags=("--smooth-duration", "0"), exact=True)),
            ("empty", lambda: blank_delivery(pair, root, "empty", b"", split=True)),
            ("whitespace", lambda: blank_delivery(
                single, root, "whitespace", b" \r\n\t\n", split=False,
            )),
            ("utf16-whitespace", lambda: blank_delivery(
                single, root, "utf16-whitespace", " \r\n\t\u00a0".encode("utf-16"), split=False,
            )),
            ("missing", lambda: rejected(single, root / "missing.srt", root / "missing", missing=True)),
        ]
        for mode, flags in (("history", ()), ("simple", ("--use-simple-smoothing",)),
                            ("zero", ("--smooth-duration", "0"))):
            name = f"brief-{mode}"
            cases.append((name, place(brief, name, ["single"] if mode == "history" else box_split_box,
                                      cue=continuous_cue(brief), flags=flags, audio=True)))
            name = f"cut-{mode}"
            cases.append((name, place(edited, name, box_split_box, cue=continuous_cue(edited),
                                      flags=flags, audio=True)))
        for name, content in [
            ("junk", b"Leading junk\n" + SRT),
            ("no-text", b"1\n00:00:00,300 --> 00:00:00,900\n"),
        ]:
            srt = root / f"{name}.srt"
            srt.write_bytes(content)
            cases.append((name, lambda srt=srt, name=name: rejected(undecodable, srt, root / name)))
        failures = []
        for name, case in cases:
            try:
                case()
            except AssertionError as error:
                failures.append(f"{name}: {error}")
        assert not failures, "\n".join(failures)
    print("Verified local caption delivery, frame and audio timing, split layout, and early errors")
