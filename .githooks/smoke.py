"""Check frame counts and presentation times through the release CLI on CPU."""

import json
import subprocess
import tempfile
from pathlib import Path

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
    for name, options in [("history", []), ("simple", ["--use-simple-smoothing"]),
                          ("none", ["--smooth-duration", "0"])]:
        output = root / f"{name}.mp4"
        subprocess.run([
            "cargo", "run", "--locked", "--release", "--", "--headless",
            "--device", "cpu:0", "--source", str(source), "--output-filepath",
            str(output), *options,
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
