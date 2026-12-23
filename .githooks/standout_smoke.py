"""Check faceless admission and printed-person graphics through the CPU CLI."""

import subprocess

from caption_frames import face_pixel
from follow_smoke import assert_centered_shirt, convert, decoded, figure, shirt_columns, stages, turned_head

COUNT = 18


def standout_source(root, *, slide=False, scene_text=False):
    centre = 500 if slide else 160
    name = "printed-person" if slide else "turned-person"
    if scene_text:
        name += "-with-text"
    source = root / f"{name}.mp4"
    data = bytearray()
    for y in range(360):
        background = bytes(face_pixel(0, y, [], False))
        for x in range(640):
            offset = x - centre
            h, v = offset / 45, (y - 90) / 45
            colour = turned_head(h, v)
            if colour is not None:
                data.extend(colour)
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
    elif scene_text:
        filters = [
            "-vf",
            "drawtext=font=Arial:text=LIVE CONCERT:fontsize=48:fontcolor=white:x=245:y=292",
        ]
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "rawvideo", "-pixel_format", "rgb24",
        "-video_size", "640x360", "-framerate", "12", "-i", "-",
        *filters, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "0",
        str(source),
    ], input=data * COUNT, check=True)
    return source


def check_standout_person(root, binary, timeline, source, name, flags):
    output = root / f"standout-{name}.mp4"
    result = convert(binary, source, output, *flags)
    assert result.returncode == 0, result.stderr
    frames = decoded(output)
    assert len(frames) == COUNT and timeline(output) == timeline(source), name
    if name == "none":
        # At 12 fps the third frame is too early and the fourth reaches 0.25 s.
        early = shirt_columns(frames[2])
        mean = sum(early) / len(early) if early else None
        assert mean is not None and mean < 90, ("shirt before admission", mean)
        assert_centered_shirt(frames[3], "shirt at admission")
    assert_centered_shirt(frames[-1], name)
    measured = stages(output)
    if "--keep-text" in flags:
        assert measured.get("graphics", {}).get("count", 0) > 0, measured
    joint = measured.get("joint", {})
    assert joint.get("count") == COUNT, (name, joint)


def check_standout(root, binary, timeline, smoothers):
    source = standout_source(root)
    for name, flags in smoothers:
        check_standout_person(root, binary, timeline, source, name, flags)
    scene = standout_source(root, scene_text=True)
    check_standout_person(root, binary, timeline, scene, "text", ["--keep-text"])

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
