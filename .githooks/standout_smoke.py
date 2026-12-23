"""Check faceless admission and printed-person graphics through the CPU CLI."""

import subprocess

from caption_frames import face_pixel
from follow_smoke import convert, decoded, figure, stages

COUNT = 18


def standout_source(root, *, slide=False):
    centre = 500 if slide else 160
    name = "printed-person" if slide else "turned-person"
    source = root / f"{name}.mp4"
    data = bytearray()
    for y in range(360):
        background = bytes(face_pixel(0, y, [], False))
        for x in range(640):
            offset = x - centre
            h, v = offset / 45, (y - 90) / 45
            if (h / 0.85)**2 + ((v + 0.05) / 1.1)**2 < 1:
                shade = 1 + 0.5 * max(0, -(h + v) / 2)
                data.extend(int(channel * shade) for channel in (60, 42, 30))
            elif abs(offset) < 100:
                data.extend(figure(offset, y, True))
            else:
                data.extend((48, 48, 48) if slide else background)
    filters = []
    if slide:
        filters = ["-vf", ",".join(
            f"drawtext=font=Arial:text={text}:fontsize=48:fontcolor=white:x=20:y={y}"
            for text, y in [("EVENT GUIDE", 66), ("STAGE TIMES", 132)]
        )]
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "rawvideo", "-pixel_format", "rgb24",
        "-video_size", "640x360", "-framerate", "12", "-i", "-",
        *filters, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "0",
        str(source),
    ], input=data * COUNT, check=True)
    return source


def assert_centered_shirt(frame, name):
    columns = [
        pixel % 360
        for pixel, (r, g, b) in enumerate(zip(frame[::3], frame[1::3], frame[2::3]))
        if g > 95 and g - r > 45 and g - b > 40
    ]
    assert len(columns) > 5000 and 90 < sum(columns) / len(columns) < 270, (name, len(columns))


def check_standout(root, binary, timeline, smoothers):
    source = standout_source(root)
    expected_times = timeline(source)
    for name, flags in [*smoothers, ("text", ["--keep-text"])]:
        output = root / f"standout-{name}.mp4"
        result = convert(binary, source, output, *flags)
        assert result.returncode == 0, result.stderr
        frames = decoded(output)
        assert len(frames) == COUNT and timeline(output) == expected_times, name
        assert_centered_shirt(frames[-1], name)
        joint = stages(output).get("joint", {})
        assert joint.get("count") == COUNT, (name, joint)

    slide = standout_source(root, slide=True)
    output = root / "printed-cropped.mp4"
    result = convert(binary, slide, output, "--smooth-duration", "0")
    assert result.returncode == 0, result.stderr
    assert_centered_shirt(decoded(output)[-1], "printed person without keep-text")

    output = root / "printed-letterboxed.mp4"
    result = convert(binary, slide, output, "--keep-text")
    assert result.returncode == 0, result.stderr
    frames = decoded(output)
    assert len(frames) == COUNT
    assert all(max(frame[40 * 360 * 3:41 * 360 * 3]) < 12 for frame in frames)
    assert all(frame[(100 * 360 + 4) * 3 + 1] > 25 for frame in frames)
    assert stages(output).get("graphics", {}).get("count") == COUNT
    print("Verified faceless framing, source times, joint inference and printed-person letterboxing")
