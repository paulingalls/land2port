"""Exercise local captions and subject placement through the release CLI."""

import json
import os
import struct
import subprocess
import tempfile
from fractions import Fraction
from pathlib import Path

WIDTH, HEIGHT = 360, 640
SAMPLE_RATE = 48_000
CUE_START, CUE_END = Fraction(3, 10), Fraction(9, 10)
SRT = b"1\n00:00:00,300 --> 00:00:00,900\nLOCAL CAPTION\n"


def face_pixel(x, y, centers):
    color = (96, 110, 120)
    for center_x in centers:
        horizontal = (x - center_x) / 65
        vertical = (y - 140) / 65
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


def fixture(directory, name, centers):
    image = directory / f"{name}.ppm"
    source = directory / f"{name}.mov"
    rgb = bytearray()
    for y in range(360):
        for x in range(640):
            rgb.extend(face_pixel(x, y, centers))
    image.write_bytes(b"P6\n640 360\n255\n" + rgb)
    command(
        "ffmpeg", "-v", "error", "-loop", "1", "-framerate", "6", "-i", image,
        "-f", "lavfi", "-i", "sine=sample_rate=48000:duration=1",
        "-vf", r"setpts=PTS+12+2*gte(N\,6)+3*gte(N\,11)",
        "-af", "adelay=500:all=1,asetpts=PTS+2.25/TB", "-frames:v", "12",
        "-fps_mode", "passthrough", "-c:v", "libx264", "-bf", "3",
        "-pix_fmt", "yuv420p", "-c:a", "pcm_s16le", source,
    )
    return source


def run_cli(source, srt, attempt, *, device="cpu:0", stack=True):
    attempt.mkdir()
    output, runs = attempt / "delivered.mp4", attempt / "runs"
    env = os.environ.copy()
    env.pop("OPENAI_API_KEY", None)
    env["LAND2PORT_RUNS_DIR"] = str(runs)
    # Without --quiet, cargo echoes the arguments to stderr and hides a missing path.
    cli = [
        "cargo", "run", "--quiet", "--locked", "--release", "--", "--headless",
        "--device", device, "--object", "face", "--object-prob-threshold", "0.4",
        "--source", str(source), "--captions-file", str(srt),
        "--output-filepath", str(output),
    ]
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


def captioned_delivery(source, srt, attempt, **options):
    srt.write_bytes(SRT)
    output = delivery(source, srt, attempt, **options)
    _, source_tick, source_times, source_tail = video_clock(source)
    stream, output_tick, times, tail = video_clock(output)
    expected = [time - source_times[0] for time in source_times]
    tolerance = max(source_tick, output_tick)
    expected_end = expected[-1] + source_tail
    assert len(times) == len(expected), times
    assert all(abs(a - b) <= tolerance for a, b in zip(times, expected)), (times, expected)
    assert abs(tail - source_tail) <= tolerance, (tail, source_tail)
    stream_end = (int(stream["start_pts"]) + int(stream["duration_ts"])) * output_tick
    assert abs(stream_end - expected_end) <= tolerance, (stream_end, expected_end)

    frames = decoded_frames(output)
    assert len(frames) == len(times)
    counts = [caption_pixels(frame) for frame in frames]
    visible = [CUE_START <= time < CUE_END for time in expected]
    assert any(visible) and not visible[0] and not visible[-1]
    assert all(count > 100 if cue else count < 20 for count, cue in zip(counts, visible)), counts
    assert_face(frames[0], 0, HEIGHT)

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


def split_delivery(source, srt, attempt):
    srt.write_bytes(SRT)
    output = delivery(source, srt, attempt)
    run, = (attempt / "runs").iterdir()
    clean = decoded_frames(run / "processed_video.mp4")[2]
    assert_face(clean, 0, HEIGHT // 2)
    assert_face(clean, HEIGHT // 2, HEIGHT)
    frame = decoded_frames(output)[2]
    rows = [
        pixel // WIDTH
        for pixel in range(WIDTH * HEIGHT)
        if min(frame[pixel * 3:pixel * 3 + 3]) > 210
        and min(clean[pixel * 3:pixel * 3 + 3]) < 175
    ]
    assert rows and abs((min(rows) + max(rows)) / 2 - HEIGHT / 2) <= HEIGHT * 0.02, (
        "split caption rows", min(rows), max(rows)
    )


def blank_delivery(source, root, name, content, *, split):
    srt = root / f"{name}.srt"
    srt.write_bytes(content)
    output = delivery(source, srt, root / name)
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
        single = fixture(root, "single", (120,))
        pair = fixture(root, "pair", (120, 520))
        undecodable = root / "invalid.mov"
        undecodable.touch()
        cases = [
            ("caption", lambda: captioned_delivery(
                single, root / "editor's cue: local.srt", root / "caption",
            )),
            ("split-8-8", lambda: split_delivery(pair, root / "pair.srt", root / "split-8-8")),
            ("empty", lambda: blank_delivery(pair, root, "empty", b"", split=True)),
            ("whitespace", lambda: blank_delivery(
                single, root, "whitespace", b" \r\n\t\n", split=False,
            )),
            ("utf16-whitespace", lambda: blank_delivery(
                single, root, "utf16-whitespace", " \r\n\t\u00a0".encode("utf-16"), split=False,
            )),
            ("missing", lambda: rejected(single, root / "missing.srt", root / "missing", missing=True)),
        ]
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
