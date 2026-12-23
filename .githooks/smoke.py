"""Check frame counts, presentation times and peak memory through the CPU CLI."""

import json
import os
import platform
import subprocess
import sys
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True
from caption_frames import face_pixel
from subtitle_smoke import check_subtitles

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


def check_text_layout(directory, binary):
    def fixture(name, pattern, labels):
        path = directory / f"{name}.mp4"
        filters = ",".join(
            f"drawtext=font=Arial:text={label}:fontsize=60:fontcolor=white:x={x}:y={y}"
            for label, x, y in labels
        )
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", pattern,
            "-vf", filters, "-t", "1", "-c:v", "libx264", "-crf", "0",
            "-pix_fmt", "yuv420p", str(path),
        ], check=True)
        return path

    def convert(source, name, *flags, success=True):
        output = directory / f"{name}.mp4"
        result = subprocess.run([
            binary, "--headless", "--device", "cpu:0", "--source", str(source),
            "--output-filepath", str(output), *flags,
        ], cwd=directory, capture_output=True, text=True, timeout=120)
        if not success:
            assert result.returncode and "CLIP ViT-B/32" in result.stderr, result.stderr
            return
        assert result.returncode == 0, result.stdout + result.stderr
        return subprocess.check_output([
            "ffmpeg", "-v", "error", "-i", str(output), "-fps_mode", "passthrough",
            "-pix_fmt", "gray", "-f", "rawvideo", "-threads", "1", "-",
        ])

    # Lossy encoding changes the CLIP score of this gradient.
    scene = fixture(
        "scene", "gradients=s=960x540:c0=0x305080:c1=0xe0b090:n=2:seed=3:speed=0.00001:rate=6",
        [("exit", 780, 450)],
    )
    slate = fixture(
        "slate", "color=c=0x303030:s=960x540:r=6",
        [("LOCAL NEWS REPORT", 35, 75), ("2026", 40, 310), ("150", 820, 310)],
    )
    cropped = convert(scene, "scene-off")
    assert convert(scene, "scene-keep", "--keep-text") == cropped, "exit sign changed the scene crop"
    prioritized = convert(scene, "scene-priority", "--prioritize-text")
    assert prioritized != cropped, "the scene fixture must pass the OCR area gate"

    picture = convert(slate, "slate-keep", "--keep-text")
    width, height = 540, 960
    size = width * height
    assert len(picture) == 6 * size
    for index in range(6):
        start = index * size
        assert max(picture[start + 80 * width:start + 81 * width]) < 8
        row = start + 260 * width
        assert picture[row + 2] > 25 and picture[row + width - 3] > 25, index

    # CLIP accepts the slate, so only the text gate can leave it cropped.
    assert convert(slate, "slate-gated", "--keep-text", "--text-area-threshold", "0.9") == \
        convert(slate, "slate-off"), "the image model overrode the text gate"

    invalid_model = directory / "Xenova/clip-vit-base-patch32/onnx/vision_model_quantized.onnx"
    invalid_model.parent.mkdir(parents=True)
    invalid_model.write_bytes(b"invalid ONNX")
    convert(scene, "missing-encoder", "--keep-text", success=False)
    assert convert(scene, "off-beside-encoder") == cropped
    assert convert(scene, "priority-beside-encoder", "--prioritize-text") == prioritized
    assert convert(scene, "both-beside-encoder", "--keep-text", "--prioritize-text") == prioritized
    print("Verified text layouts and model startup through the CLI")


def check_memory(root, label, frame_counts, *, keep_text=False):
    # One frame per second makes the subtitle scan read every frame. Its smaller
    # input leaks less per call than the full-frame models, so it needs a lower limit.
    rate, limit = (1, 60_000_000) if keep_text else (10, 300_000_000)
    peaks = []
    for frames in frame_counts:
        source = root / f"{label}-{frames}.mp4"
        output = root / f"{label}-{frames}-portrait.mp4"
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
            f"testsrc2=size=320x180:rate={rate}", "-frames:v", str(frames),
            "-c:v", "libx264", str(source),
        ], check=True)
        command = [
            "cargo", "run", "--locked", "--release", "--", "--headless",
            "--device", "cpu:0", "--object", "face", "--source", str(source),
            "--output-filepath", str(output),
        ]
        if keep_text:
            command.append("--keep-text")
        with subprocess.Popen(command) as conversion:
            # Cargo execs the converter on Unix, so this is its own peak RSS.
            _, status, usage = os.wait4(conversion.pid, 0)
            conversion.returncode = os.waitstatus_to_exitcode(status)
            if conversion.returncode:
                raise subprocess.CalledProcessError(conversion.returncode, command)
        peaks.append(usage.ru_maxrss * (1 if platform.system() == "Darwin" else 1024))
        if keep_text:
            stages = json.loads(Path(f"{output}.metrics.json").read_text())["stages"]
            ocr_calls = stages.get("ocr", {}).get("count", 0)
            if ocr_calls != frames:
                raise SystemExit(f"{label}: expected {frames} OCR calls, got {ocr_calls}")
    growth = peaks[1] - peaks[0]
    print(f"{label} {frame_counts}: peak RSS {peaks} bytes, growth {growth} bytes")
    if growth >= limit:
        raise SystemExit(f"{label}: peak RSS growth must be below {limit:,} bytes")


with tempfile.TemporaryDirectory() as directory:
    root = Path(directory)
    source = root / "landscape.mp4"
    output = root / "portrait.mp4"
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        "testsrc2=size=320x180:rate=6:duration=1", "-c:v", "libx264", str(source),
    ], check=True)
    subprocess.run([
        "cargo", "run", "--locked", "--release", "--", "--headless",
        "--device", "cpu:0", "--object", "face", "--use-stack-crop",
        "--source", str(source), "--output-filepath", str(output),
    ], check=True)
    probe = subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-count_frames",
        "-show_entries", "stream=width,height,r_frame_rate,nb_read_frames",
        "-of", "json", str(output),
    ])
    stream = json.loads(probe)["streams"][0]
    expected = dict(width=180, height=320, r_frame_rate="6/1", nb_read_frames="6")
    if any(stream.get(k) != v for k, v in expected.items()):
        raise SystemExit(f"Expected {expected}, got {stream}")
    print("Verified six 180x320 frames at 6 fps")

    # A nonzero origin, reordered H.264 frames and unequal gaps, including one
    # just before EOF. Frame counts and average FPS alone miss this regression.
    source = root / "irregular.mp4"
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        "testsrc2=size=320x180:rate=30:duration=1",
        "-vf", "setpts=PTS+60+7*gte(N\\,8)+3*gte(N\\,29)",
        "-fps_mode", "passthrough", "-c:v", "libx264", "-bf", "3", str(source),
    ], check=True)

    def timeline(path):
        data = json.loads(subprocess.check_output([
            "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
            "frame=best_effort_timestamp_time,duration_time", "-of", "json", str(path),
        ]))
        frames = data["frames"]
        times = [float(frame["best_effort_timestamp_time"]) for frame in frames]
        times.append(times[-1] + float(frames[-1]["duration_time"]))
        return [round(time - times[0], 6) for time in times]

    expected = timeline(source)
    smoothers = [
        ("history", []), ("simple", ["--use-simple-smoothing"]),
        ("none", ["--smooth-duration", "0"]),
    ]
    for text_mode, flags in [("plain", []), ("keep-text", ["--keep-text"])]:
        for smoother, options in smoothers:
            name = f"{smoother}-{text_mode}"
            output = root / f"{name}.mp4"
            subprocess.run([
                "cargo", "run", "--locked", "--release", "--", "--headless",
                "--device", "cpu:0", "--source", str(source), "--output-filepath",
                str(output), *flags, *options,
            ], check=True)
            actual = timeline(output)
            if actual != expected:
                raise SystemExit(f"{name} timing mismatch. Expected {expected}, got {actual}")
            duration = float(subprocess.check_output([
                "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                "stream=duration", "-of", "csv=p=0", str(output),
            ]))
            if abs(duration - expected[-1]) > 0.000002:
                raise SystemExit(f"{name} ends at {duration}, expected {expected[-1]}")
            print(f"Verified {name} preserves all 30 presentation times and final duration")

    # MJPEG frames are independent. Damage one payload without disturbing
    # the AVI index so the next frame can still be read at its original time.
    source = root / "damaged.avi"
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
        "testsrc2=size=320x180:rate=10:duration=1", "-c:v", "mjpeg", str(source),
    ], check=True)
    packets = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_entries", "packet=pos,size",
        "-of", "json", str(source),
    ]))["packets"]
    expected = timeline(source)
    del expected[4]
    with source.open("r+b") as video:
        video.seek(int(packets[4]["pos"]))
        video.write(bytes(int(packets[4]["size"])))
    output = root / "recovered.mp4"
    subprocess.run([
        "cargo", "run", "--locked", "--release", "--", "--headless",
        "--device", "cpu:0", "--source", str(source), "--output-filepath", str(output),
    ], check=True)
    actual = timeline(output)
    if actual != expected:
        raise SystemExit(f"Corrupt packet recovery expected {expected}, got {actual}")
    print("Verified nine playable frames and the gap left by a corrupt packet")

    check_followed_face(root, Path("target/release/land2port").resolve(), timeline, smoothers)
    check_subtitles(root, Path("target/release/land2port").resolve(), timeline, smoothers)
    check_text_layout(root, Path("target/release/land2port").resolve())

    if platform.machine().lower() in ("arm64", "aarch64"):
        # Shorter ranges leave scan and detector growth too close to their limits.
        check_memory(root, "keep-text", (20, 160), keep_text=True)
        check_memory(root, "detector", (20, 160))
    else:
        print("Skipping Arm inference memory checks on this architecture")
