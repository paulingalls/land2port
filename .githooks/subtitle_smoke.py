"""Exercise the subtitle scan with real OCR and uneven source timestamps."""

import json
import subprocess
from pathlib import Path

from caption_frames import WIDTH, HEIGHT, portrait_source


def subtitle_fixture(root):
    smooth = portrait_source(root, "smooth", [(120, 65)])
    checker = portrait_source(root, "checker", [(120, 65)], checker=True)

    def line(words, y, *, x="(w-tw)/2", enable="1"):
        return (
            f"drawtext=font=Arial:text={words}:fontsize=26:fontcolor=white:"
            f"borderw=2:x={x}:y={y}:enable='{enable}'"
        )

    pair_window = "between(t,3,5.75)"
    first = line("THE TRAIN LEAVES AT DAWN", 252, enable=pair_window)
    second = line("WAIT FOR ME", 282, enable=pair_window)
    strap = line("LOCAL NEWS", 252, x="65") + "," + line("STUDIO", 282, x="65")
    shots = [
        (checker, 8, strap),
        (smooth, 28, first + "," + second),
        (checker, 8, strap),
        # A channel logo level with the subtitle must not join its line.
        (smooth, 8, line("THE TRAIN LEAVES AT DAWN", 252) + "," + line("LIVE", 252, x="565")),
    ]
    inputs = []
    filters = []
    expected = []
    for index, (image, count, text) in enumerate(shots):
        inputs.extend(["-loop", "1", "-framerate", "4", "-i", str(image)])
        filters.append(f"[{index}:v]trim=end_frame={count},{text}[s{index}]")
        expected.extend([index in (1, 3)] * count)
    joined = "".join(f"[s{i}]" for i in range(len(shots)))
    filters.append(f"{joined}concat=n={len(shots)}:v=1:a=0,settb=1/4,"
                   "setpts=PTS+8+gte(N\\,2)+gte(N\\,50)")
    small = root / "subtitles-360p.mp4"
    subprocess.run([
        "ffmpeg", "-v", "error", *inputs, "-filter_complex", ";".join(filters),
        "-fps_mode", "passthrough", "-c:v", "libx264", "-bf", "3",
        "-pix_fmt", "yuv420p", str(small),
    ], check=True)
    # OCR splits these capitals into separate words once the clip is enlarged.
    source = root / "subtitles.mp4"
    subprocess.run([
        "ffmpeg", "-v", "error", "-i", str(small), "-vf", "scale=1920:1080:flags=lanczos",
        "-fps_mode", "passthrough", "-copyts", "-c:v", "libx264", "-preset", "veryfast",
        "-bf", "3", "-pix_fmt", "yuv420p", str(source),
    ], check=True)
    return source, expected


def check_subtitles(root, binary, timeline, smoothers):
    source, expected = subtitle_fixture(root)

    def convert(name, *flags):
        output = root / f"subtitle-{name}.mp4"
        result = subprocess.run([
            binary, "--headless", "--device", "cpu:0", "--object-prob-threshold", "0.4",
            "--source", str(source), "--output-filepath", str(output), *flags,
        ], capture_output=True, text=True, timeout=120)
        assert result.returncode == 0, result.stdout + result.stderr
        assert timeline(output) == timeline(source), name
        stages = json.loads(Path(f"{output}.metrics.json").read_text())["stages"]
        pixels = subprocess.check_output([
            "ffmpeg", "-v", "error", "-i", str(output), "-fps_mode", "passthrough",
            "-vf", f"scale={WIDTH}:{HEIGHT}", "-pix_fmt", "gray", "-f", "rawvideo", "-threads", "1", "-",
        ])
        return stages, pixels

    for name, options in smoothers:
        stages, pixels = convert(name, "--keep-text", *options)
        size = WIDTH * HEIGHT
        assert len(pixels) == len(expected) * size, name
        actual = [
            max(pixels[start + 40 * WIDTH:start + 41 * WIDTH]) < 8
            for start in range(0, len(pixels), size)
        ]
        mismatches = [i for i, (a, b) in enumerate(zip(actual, expected)) if a != b]
        assert not mismatches, (name, mismatches)
        assert 0 < stages["subtitle_ocr"]["count"] < len(expected), name

    off, _ = convert("off")
    priority, prioritized = convert("priority", "--prioritize-text")
    both, combined = convert("both", "--keep-text", "--prioritize-text")
    assert all("subtitle_ocr" not in stages for stages in (off, priority, both))
    assert combined == prioritized
    print("Verified subtitle layouts and timing through the CLI")
