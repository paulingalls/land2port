"""Exercise face continuation and joint fallback through the CLI."""

import json
import platform
import re
import subprocess
from pathlib import Path

from caption_frames import face_pixel


# At 12 fps a face is established on its fourth frame. The joint model runs until then.
UNSETTLED = 3


def check_followed_face(root, binary, timeline, smoothers):
    # The unobscured opening seeds the track. The altered face scores between
    # the continuation limit and the default admission threshold as it moves.
    def sprite(covered):
        rows = []
        for y in range(360):
            row = bytearray()
            for x in range(-68, 68):
                h, v = x / 45, (y - 145) / 45
                if covered and h > 0.3 and (h / 0.9)**2 + ((v + 0.15) / 1.12)**2 < 1.2:
                    row.extend((45, 30, 22))
                else:
                    row.extend(face_pixel(x, y, [(0, 45)], False))
            rows.append(row)
        return rows

    opening, moving = sprite(False), sprite(True)
    source = root / "followed-face.mp4"
    centres = [160] * 8 + list(range(176, 513, 16))
    data = bytearray()
    for index, centre in enumerate(centres):
        for y, row in enumerate(opening if index < 8 else moving):
            background = bytes(face_pixel(0, y, [], False))
            data.extend(background * (centre - 68) + row + background * (572 - centre))
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "rawvideo", "-pixel_format", "rgb24",
        "-video_size", "640x360", "-framerate", "12", "-i", "-",
        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "0", str(source),
    ], input=data, check=True)

    expected = timeline(source)
    for name, flags in [*smoothers, ("no-follow", ["--no-follow", "--smooth-duration", "0"])]:
        output = root / f"followed-{name}.mp4"
        subprocess.run([
            str(binary), "--headless", "--device", "cpu:0", "--source", str(source),
            "--output-filepath", str(output), *flags,
        ], check=True)
        joint = stages(output).get("joint", {}).get("count", 0)
        assert joint == (0 if name == "no-follow" else UNSETTLED), (name, joint)
        if timeline(output) != expected:
            raise SystemExit(f"{name}: followed face changed frame times")
        rgb = subprocess.check_output([
            "ffmpeg", "-v", "error", "-i", str(output), "-f", "rawvideo",
            "-pix_fmt", "rgb24", "-threads", "1", "-",
        ])
        frame_bytes = 360 * 640 * 3
        if len(rgb) != len(centres) * frame_bytes:
            raise SystemExit(f"{name}: wrong followed-face frame count")
        for index in [0, len(centres) - 3, len(centres) - 1]:
            frame = rgb[index * frame_bytes:(index + 1) * frame_bytes]
            skin = []
            for pixel, (r, g, b) in enumerate(zip(frame[::3], frame[1::3], frame[2::3])):
                if r > 150 and r - g > 28 and g - b > 12:
                    skin.append(pixel % 360)
            if name == "no-follow" and index:
                if len(skin) >= 50:
                    raise SystemExit(f"{name}: the faint face stayed in the crop at frame {index}")
            elif len(skin) < 800 or not 90 < sum(skin) / len(skin) < 290:
                raise SystemExit(f"{name}: crop lost the moving face at frame {index} ({len(skin)} skin pixels)")
        print(f"Verified followed-face crop and source times for {name}")


def turned_head(h, v):
    if (h / 0.85)**2 + ((v + 0.05) / 1.1)**2 < 1:
        shade = 1 + 0.5 * max(0, -(h + v) / 2)
        return tuple(int(value * shade) for value in (60, 42, 30))
    return None


def turning_source(root):
    opening_frames = 8
    centres = [160] * (opening_frames + 2) + list(range(192, 513, 32)) + [512] * 14
    sprites = []
    for turned in [False, True]:
        rows = []
        for y in range(360):
            row = bytearray()
            for x in range(-68, 68):
                h, v = x / 45, (y - 145) / 45
                colour = turned_head(h, v) if turned else None
                row.extend(colour or face_pixel(x, y, [(0, 45)], False))
            rows.append(row)
        sprites.append(rows)

    source = root / "turned-away.mp4"
    data = bytearray()
    for index, centre in enumerate(centres):
        for y, row in enumerate(sprites[index >= opening_frames]):
            if y < 30:
                shade = 210 if index & (1 << (y // 5)) else 74
                data.extend(bytes([shade]) * (640 * 3))
            else:
                background = bytes(face_pixel(0, y, [], False))
                data.extend(background * (centre - 68) + row + background * (572 - centre))
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "rawvideo", "-pixel_format", "rgb24",
        "-video_size", "640x360", "-framerate", "12", "-i", "-",
        "-vf", r"setpts=PTS+24+gte(N\,4)+gte(N\,28),"
        "drawtext=font=Arial:text=LIVE CONCERT:fontsize=56:fontcolor=white:x=18:y=292",
        "-fps_mode", "passthrough", "-c:v", "libx264", "-pix_fmt", "yuv420p",
        "-crf", "0", str(source),
    ], input=data, check=True)
    return source, opening_frames, len(centres)


def convert(binary, source, output, *flags, device="cpu:0", cwd=None):
    return subprocess.run([
        str(binary), "--headless", "--device", device, "--source", str(source),
        "--output-filepath", str(output), *flags,
    ], cwd=cwd, capture_output=True, text=True, timeout=120)


def decoded(path):
    rgb = subprocess.check_output([
        "ffmpeg", "-v", "error", "-i", str(path), "-fps_mode", "passthrough",
        "-f", "rawvideo", "-pix_fmt", "rgb24", "-threads", "1", "-",
    ])
    size = 360 * 640 * 3
    assert len(rgb) % size == 0
    return [rgb[start:start + size] for start in range(0, len(rgb), size)]


def stages(output):
    return json.loads(Path(f"{output}.metrics.json").read_text())["stages"]


def check_turning_frames(root, binary, source, timeline, smoothers, opening, count):
    for name, flags in [*smoothers, ("keep-text", ["--keep-text", "--smooth-duration", "0"])]:
        output = root / f"turned-{name}.mp4"
        result = convert(binary, source, output, *flags)
        assert result.returncode == 0, result.stderr
        pixels = decoded(output)
        assert len(pixels) == count
        identities = [
            sum((frame[((40 + (5 * bit + 2) * 4 // 3) * 360 + 180) * 3] > 142) << bit
                for bit in range(6))
            for frame in pixels
        ]
        assert identities == list(range(count)), (name, identities)
        assert timeline(output) == timeline(source), name
        hair = []
        for y in range(200, 315, 4):
            start = y * 360 * 3
            for x in range(360):
                r, g, b = pixels[-1][start + 3*x:start + 3*x + 3]
                if 48 < r < 103 and r - g > 11 and g - b > 7:
                    hair.append(x)
        assert len(hair) > 700 and 105 < sum(hair) / len(hair) < 255, (name, len(hair))
        measured = stages(output)
        assert measured.get("joint", {}).get("count") == count - opening + UNSETTLED, (name, measured)
        if name == "keep-text":
            assert "ocr" not in measured, measured
    print("Verified head fallback, source times, frame order and keep-text subject gating")


def check_priority(root, binary, source):
    for text_flags in [[], ["--keep-text"]]:
        reference = root / "priority-stateless.mp4"
        output = root / "priority-following.mp4"
        flags = ["--prioritize-text", "--smooth-duration", "0", *text_flags]
        for destination, extra in [(reference, ["--no-follow"]), (output, [])]:
            result = convert(binary, source, destination, *flags, *extra)
            assert result.returncode == 0, result.stderr
        assert decoded(output) == decoded(reference), text_flags
    print("Verified priority-text output with and without head fallback")


def check_joint_lifecycle(root, binary, source):
    config = (Path(__file__).resolve().parents[1] / "src/config.rs").read_text()
    model = re.search(r'JOINT_MODEL: &str\s*=\s*"([^"]+)"', config)
    assert model, "expected the joint model reference in config.rs"
    reference = model.group(1)
    directory = root / "bad-joint"
    poisoned = directory / reference
    poisoned.parent.mkdir(parents=True)
    poisoned.write_bytes(b"invalid model")
    output = directory / "output.mp4"
    result = convert(binary, source, output, cwd=directory)
    assert result.returncode and "DEIMv2-Wholebody34 N" in result.stderr, result.stderr
    assert reference in result.stderr, result.stderr
    for flags in [["--no-follow"], ["--object", "head"]]:
        result = convert(binary, source, output, *flags, cwd=directory)
        assert result.returncode == 0, result.stderr
        assert "joint" not in stages(output)
    if platform.system() == "Darwin":
        for device in ["cuda:0", "trt:0"]:
            result = convert(binary, source, output, device=device, cwd=directory)
            messages = [line for line in result.stderr.splitlines() if "head and body fallback disabled" in line]
            assert len(messages) == 1 and device in messages[0], result.stderr
            assert reference not in result.stderr, result.stderr
    print("Verified joint model load failure and disabled paths")


def check_head_fallback(root, binary, timeline, smoothers):
    source, opening, count = turning_source(root)
    check_turning_frames(root, binary, source, timeline, smoothers, opening, count)
    check_priority(root, binary, source)
    check_joint_lifecycle(root, binary, source)
    check_body_fallback(root, binary, timeline, smoothers)


def figure(x, y, hidden):
    def shade(colour, light):
        return tuple(int(channel * light) for channel in colour)

    if y < 140 and not hidden:
        colour = face_pixel(x, y + 55, [(0, 45)], False)
        if colour != face_pixel(0, y + 55, [], False):
            return colour
    side = abs(x)
    if 135 <= y < 220 and side < 39 * (1 - 0.28 * (y - 135) / 85):
        return shade((37, 135, 64), 1.15 - x / 200 + 0.04 * ((x + y) % 5))
    if 143 <= y < 236 and abs(side - (39 + (y - 135) * 0.11)) < max(7, 13 - (y - 135) / 16):
        sleeve = (31, 115, 52) if y <= 167 else (154, 113, 92)
        return shade(sleeve, 1.05 - x / 200)
    if 214 <= y < 342 and abs(side - (22 + (y - 220) * 0.11)) < max(7, 22 - (y - 220) / 12):
        return shade((45, 55, 88), 1.07 - x / 215)
    if 333 < y < 347 and abs(side - (22 + 122 * 0.11)) < 15:
        return (36, 28, 23)
    return face_pixel(0, y, [], False)


def shirt_columns(frame):
    return [
        pixel % 360
        for pixel, (r, g, b) in enumerate(zip(frame[::3], frame[1::3], frame[2::3]))
        if g > 95 and g - r > 45 and g - b > 40
    ]


def assert_centered_shirt(frame, name):
    columns = shirt_columns(frame)
    mean = sum(columns) / len(columns) if columns else None
    assert len(columns) > 5000 and 90 < mean < 270, (name, len(columns), mean)


def check_body_fallback(root, binary, timeline, smoothers):
    opening = 8
    centres = [160] * (opening + 2) + list(range(180, 481, 20)) + [480] * 12
    source = root / "headless-body.mp4"
    radius = 82
    sprites = [
        [bytes(c for x in range(-radius, radius) for c in figure(x, y, hidden)) for y in range(360)]
        for hidden in (False, True)
    ]
    data = bytearray()
    for i, centre in enumerate(centres):
        for y, row in enumerate(sprites[i >= opening]):
            background = bytes(face_pixel(0, y, [], False))
            data.extend(background * (centre - radius) + row + background * (640 - radius - centre))
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "rawvideo", "-pixel_format", "rgb24",
        "-video_size", "640x360", "-framerate", "12", "-i", "-",
        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "0", str(source),
    ], input=data, check=True)

    expected_times = timeline(source)
    for name, flags in smoothers:
        output = root / f"body-{name}.mp4"
        result = convert(binary, source, output, *flags)
        assert result.returncode == 0, result.stderr
        frames = decoded(output)
        assert len(frames) == len(centres), name
        assert timeline(output) == expected_times, name
        assert_centered_shirt(frames[-1], name)
        joint = stages(output).get("joint", {})
        assert joint.get("count") == len(centres) - opening + UNSETTLED, (name, joint)
    print("Verified body fallback, source times and joint inference demand")
