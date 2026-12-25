# Land2Port

Land2Port detects subjects such as faces or heads in landscape video and crops the video to 9:16 portrait format. It can burn captions from a local SRT or styled ASS, or generate them with OpenAI Whisper.

## Features

- **🎯 Object Detection**: Uses YOLO models to detect faces, heads, sports balls, frisbees, persons, cars, motorcycles, trucks, or boats in video frames with high accuracy
- **📱 Portrait Cropping**: Automatically crops videos to 9:16 aspect ratio for mobile viewing
- **🎬 Smart Cropping Logic**: 
  - Single object: Centers crop on the detected object
  - Multiple objects: Intelligently positions crops to capture all subjects
  - Stacks two 9:8 crops for widely spaced subjects, with one person per row for two people or a pair per row for four
  - **Advanced 3-head cropping**: Specialized logic for 3-person interviews with optimized aspect ratios (9:6 + 9:10)
- **🎙️ AI Transcription (optional)**: Generates SRT captions using OpenAI Whisper when `--add-captions` is enabled
- **🎨 Caption Placement**: Captions sit on the split seam. In boxed layouts, styled ASS uses the supplied placement and SRT sits in the bottom border
- **⚡ Smooth Transitions**: Prevents jarring crop changes with intelligent smoothing
- **🔧 Flexible Configuration**: Extensive command-line options for customization
- **🎥 Cut Detection**: Intelligent scene cut detection to optimize processing
- **🖼️ Text Preservation**: Optional full-frame preservation of text graphics and burned-in subtitles
- **🎯 Specialized Processors**: Multiple video processing strategies:
  - **History Smoothing Processor**: Looks ahead to pan with moving subjects
  - **Simple Smoothing Processor**: Fast processing with basic smoothing for performance

## Installation

### Prerequisites

- **Rust** (1.92 or newer, edition 2024)
- **ffmpeg** (for video processing)
- **OpenAI API Key** (for transcription)

### Install ffmpeg

**macOS:**
```bash
brew install ffmpeg
```

**Ubuntu/Debian:**
```bash
sudo apt update
sudo apt install ffmpeg
```

**Windows:**
Download from [ffmpeg.org](https://ffmpeg.org/download.html)

### Build from Source

```bash
git clone https://github.com/paulingalls/land2port.git
cd land2port
cargo build --release
```

Model weights are **not** vendored in this repo. On first use, the required
ONNX model is downloaded automatically and cached (in the usls cache dir, e.g.
`~/Library/Caches/usls` on macOS or `~/.cache/usls` on Linux). To run fully
offline, drop matching `.onnx` files under `./model/` — a local file at that
path takes precedence over the download. See [Model weights & licensing](#model-weights--licensing).

## Usage

### Basic Usage

```bash
# Process a video with default settings
cargo run --release -- --source ./video/input.mp4

# Process with headless mode (no GUI)
cargo run --release -- --source ./video/input.mp4 --headless

# Process and add captions (extract audio, transcribe, burn, and recombine)
cargo run --release -- --source ./video/input.mp4 --add-captions

# Process with captions and custom output filepath
cargo run --release -- --source ./video/input.mp4 --add-captions --output-filepath ./final_video_with_captions.mp4

# Burn captions from an existing SRT
cargo run --release -- --source ./video/input.mp4 --captions-file ./captions.srt --output-filepath ./portrait.mp4

# Burn caller-styled ASS captions
cargo run --release -- --headless --source ./video/input.mp4 --captions-file ./captions.ass --output-filepath ./portrait.mp4
```

### Advanced Usage

```bash
# Process with custom settings
cargo run --release -- \
  --object face \
  --source ./video/input.mp4 \
  --headless \
  --use-stack-crop \
  --smooth-percentage 5.0 \
  --smooth-duration 1.5 \
  --device cuda:0 \
  --ver 11.0 \
  --scale l \
  --object-prob-threshold 0.8 \
  --use-simple-smoothing
```

### Command Line Options

#### Input/Output
- `--source <FILE>`: Input video file (default: `./video/video1.mp4`)
- `--output-filepath <FILE>`: Output filepath for the final video (default: empty string, video stays in timestamped output directory)

#### Object Detection
- `--object <TYPE>`: Object type to detect - `face`, `head`, `sports ball`, `frisbee`, `person`, `car`, `motorcycle`, `truck`, or `boat` (default: `face`)
- `--object-prob-threshold <FLOAT>`: Minimum confidence for new subjects (default: `0.75`). A matching face in the same shot can continue at two thirds of this threshold.
- `--no-follow`: Disable face continuation and joint-model following. Apply the full confidence threshold on every frame.
- `--min-area-ratio <FLOAT>`: Drop detections smaller than this fraction of the *largest* detection's area, so incidental objects (e.g. faces printed on a book cover or poster, or distant bystanders) don't inflate the object count and split the real subject across a stacked crop. The default `0.05` keeps anything down to ~1/5 the dominant object's linear size; a genuine co-subject at similar distance is always kept. Set to `0` to disable. `sports ball` objects are exempt. (default: `0.05`)

#### Model Configuration
- `--device <DEVICE>`: Processing device - `cpu:0`, `cuda:0`, `coreml` (default: `cpu:0`)
- `--scale <SCALE>`: Model scale - `n`, `s`, `m`, `l` (default: `s`)
- `--dtype <DTYPE>`: Model data type - `auto`, `f32`, `f16` (default: `auto`)
- `--ver <VERSION>`: YOLO version (default: `11.0`)

#### Cropping Options
- `--use-stack-crop` enables stacked layouts for two, three or four subjects.
- `--smooth-percentage <FLOAT>`: Smoothing threshold percentage (default: `7.5`)
- `--smooth-duration <FLOAT>`: Smoothing duration in seconds (default: `1.0`)
- `--min-split-duration <SECONDS>` sets the minimum mid-shot split duration for stacked face following with history smoothing (default `3.0`). It skips a change between splits when the first split returns within the minimum and can skip an opening split under the pair or four-times area rules below.
- `--use-simple-smoothing`: Use simple smoothing instead of history smoothing

#### Cut Detection Options
- `--cut-similarity <FLOAT>`: Cut similarity threshold (default: `0.4`)
- `--cut-start <FLOAT>`: Cut start threshold (default: `0.8`)

#### Text Processing Options
- `--keep-text`: Letterbox confirmed text graphics and shots with qualifying burned-in subtitles
- `--prioritize-text`: Letterbox when detected text meets the area threshold, regardless of selected subjects. Overrides `--keep-text`.
- `--text-area-threshold <FLOAT>`: Text area threshold for PaddleOCR model text detection - percentage of frame area covered by detected text (default: `0.008`)
- `--text-prob-threshold <FLOAT>`: Text probability threshold - minimum confidence for text detections (default: `0.85`)

#### Processing Options
- `--headless`: Run without GUI display
- `--add-captions`: Extract audio, transcribe to SRT with Whisper, burn captions into the processed video, and recombine with synchronized audio
- `--captions-file <path>` burns an existing SRT or styled ASS and keeps the aligned source audio. The CLI rejects using both caption flags together.

## How It Works

### 1. Object Detection
The tool uses YOLO to detect objects in each video frame. A new face must meet the
full confidence threshold. Once detections at that threshold span a quarter second
of source time, with no gap longer than that, the crop follows the face through
weaker detections in the same shot. A
brief detection in a crowd frames the crop only while it lasts. A followed face
can continue at two thirds of the threshold. If it disappears, it can still qualify at the lower threshold when it returns within 0.25 seconds of its
last observation, measured on the source timeline. When a followed face is
missing, the DEIMv2-Wholebody34 N detector can supply a matching head at the
face's expected position. The crop follows a face-sized box carried by the
head. When both face and head are missing, the same model can carry that box
with the body associated with the followed face or head. Only movement shared
by both body edges on each axis counts, so a limb stretching to one side does
not pan the crop. If a body match is missed or contested, body following stops
until a face or head returns. An edge exit recentres as usual.

Until the first face is followed in a shot, the crop can follow a person seen
from behind after the same head stands out on every frame for a quarter second
of source time. The head's centre must be inside a detected body and its area
must be less than half that body's area. Its head must have at least four times
the area of every other head, and its body must have at least four times the
area of any body without a detected head. A face whose detections at the full
threshold span a quarter second takes over. From then until the next cut, only faces can start tracks.
The joint model runs on every frame until then, so footage without faces converts
more slowly: a 20-second 1080p clip with CoreML took 18.5 seconds instead of 8.6.
`--no-follow` avoids the cost.

A cut clears all matches and restarts the quarter-second check. CPU and
CoreML load the joint model at startup, fetching it if needed. Download or
load failure stops conversion and names the model. CUDA and TensorRT disable
head and body fallback and report that on stderr. With `--no-follow` or any
object other than `face`, each frame uses the full threshold and the joint
model stays unloaded.
Use the `--object` param to select which type of object to detect. Current options:
- **face**: Detects faces
- **head**: Detects heads using the dedicated YOLOv8 head model
- **person**: Detects people
- **sports ball**: Detects sport balls
- **frisbee**: Detects frisbees
- **car**: Detects cars
- **motorcycle**: Detects motorcycles
- **truck**: Detects trucks
- **boat**: Detects boats

### 2. Crop Calculation
With `--object face`, a listener can hold still next to a moving speaker and stay in the crop. The converter checks for stationary prints among faces smaller than a quarter of the largest face by area. Beyond the four largest faces, it also checks faces smaller than half the largest. If a dominant stationary print hides a smaller moving speaker under the area threshold, the converter can remove the print and apply the threshold again. A face that moves returns immediately. A fully motionless shot keeps its subjects.

With `--use-stack-crop`, the converter can hold the opening of a shot while it checks for a stationary print. It buffers at most two seconds or 384 MiB of RGB frames, whichever comes first (16 frames at 3840×2160). At the memory limit, a shorter observation counts only if the candidate stayed still through the opening and another face moved. A cut or the end of the video releases unconfirmed frames in order. The memory limit applies to this buffer alone.

When the two panes would share more than half the area of the smaller pane and show the same people (based on their detection centers), the converter uses one crop centered on the largest detection.

Based on the number of detected objects, the tool calculates optimal crop areas:

- **0 objects**: Centered crop with 3:4 aspect ratio
- **1 object**: Crop centered on the detected object
- **2 objects**
  - With stacking and face following enabled, frame only the larger face if its area is at least four times the smaller face's area. This can leave a distant second person out of the crop. In 11 of 12 logged shots with a typical ratio of at least 4:1, the smaller face was in the background.
  - For that same pair, use only the larger face if the smaller is less than a third as wide as it is tall and lies within 0.2% of the source width of either side. This leaves a person mostly outside the picture out of the layout. Across 134 logs, observed width-to-height ratios for side faces included 0.16, 0.18 and 0.28, then 0.40 and above. Whole faces are near 0.7.
  - If objects are close: Single crop containing both
  - If objects are far apart: Two stacked crops (when `--use-stack-crop` is enabled). With face following on, if more than half of either face's width shows in both panes, each pane frames its own face clear of the other. Narrowing a pane zooms it in and keeps its 9:8 shape. The original split stays if either pane needs less than 60% of its full width or either face fits too tightly. This applies in every smoothing mode, including with a zero minimum.
- **3 objects** stay together when they fit in a single crop. With stacking enabled, spread-out faces use a split arrangement chosen for the shot. With face following on, layout drops the smallest of exactly three faces if the second-largest has at least six times its area. The two-face rules then apply to the remaining pair.
- **4 objects** stay together if they fit in a single crop. Otherwise, `--use-stack-crop` places the left pair on top and the right pair below when each pair fits in its own 9:8 crop.
- **5 or more objects**, or four without a viable stack, use a single crop. It frames the group when possible, follows a subject with at least 1.5 times the area of every other subject, and otherwise centers on the frame.

### 3. Smoothing
History smoothing uses up to `--smooth-duration` seconds of look-ahead to
follow a moving subject. Small movements within `--smooth-percentage` keep the
camera steady. A distant target must appear at a consistent position or along
a steady path in at least half the frames of a quarter-second span. With enough
look-ahead, the pan starts at its first sighting and takes at least a quarter
of a second.

With `--object face --use-stack-crop` and face following enabled, history
smoothing starts a mid-shot split only if it lasts at least
`--min-split-duration`. A longer `--smooth-duration` takes precedence. Missed
detections can interrupt the split for less than a quarter of the smoothing
window. When a different split is selected outside `--smooth-percentage`,
history smoothing holds the on-screen split if the target returns within that
tolerance for a quarter of the smoothing window (at least two frames) before
the minimum is up.
Lasting changes arrive on their usual frame. This check adds no buffering.
History smoothing also holds an existing split through face-size threshold
crossings shorter than a quarter of the smoothing window. Simple smoothing
and `--smooth-duration 0` choose the layout per frame.
With stacking and face following, an opening split of two layout faces can use
one fixed crop centred on the pair. The look-ahead must confirm that both faces
settle into one crop within `--min-split-duration`, and each side of the fixed
crop can clip at most a quarter of the narrower face's width until they settle.
At least three quarters of each face must stay visible throughout that hold.
The split opens as usual if the face count changes before settling or the fit
cannot be confirmed. This opening decision precedes pane separation.

If the four-times area rule holds long enough to confirm a single layout within
`--min-split-duration`, history smoothing opens the shot on the larger face.
The split stays if that face grows back within the smoothing window or shrinks
too late to confirm. When both rules apply, the side rule takes precedence and
can preserve the opening split as a person walks out of frame. A split can still
open when the second person leaves or their face is lost.
During a refused split, the single crop pans with the continuing subject while
their face overlaps the crop. It stays put if the shot returns to that crop
within a second and the subject's face centre stays inside. A second person can leave the picture during that
pan. Set `--min-split-duration 0` to disable the minimum, the hold between splits,
the opening-split check and following through refused splits.

The minimum is converted to frames at the average source rate and rounded up.
Each frame beyond the smoothing window buffers about `width × height × 3`
bytes of RGB data, with no cap. At 30 fps, the defaults use about 356 MiB of
extra memory for 1080p or 1.4 GiB for 4K.

When detections disappear mid-shot, the crop holds the last subject position.
A single subject last seen touching a side edge, or moving fast enough to
reach it within a quarter second, is treated as having left after half a
second without a return. History smoothing then pans to the centre over
about one second, starting at the loss when the look-ahead confirms it.
Simple smoothing and zero-duration mode switch to the centred crop after
half a second. A held stack stays in place. A new shot without detections
opens centred, and text graphics can still use the full frame.

### 4. Video Processing
- Crops each frame according to the calculated areas
- Maintains 9:16 aspect ratio for portrait output
- Skips corrupt packets reported as invalid data during reading or submission to the video decoder. I/O errors stop conversion.
- Preserves frame presentation times relative to the first frame, including uneven intervals and gaps. When timestamps are missing or go backwards, the converter uses the previous frame duration or the estimated frame rate.
- Checks source frames for cuts before drawing annotations. At a cut the processor finishes buffered frames using the previous shot’s targets, then starts fresh.
- `--keep-text` checks for text on frames without selected subjects. A head or body
  supporting a followed face counts as a subject. A person first followed from
  behind can guide the crop while confirmed graphics still letterbox. When
  PP-OCRv5 mobile text boxes pass the confidence and area thresholds, the
  CLIP ViT-B/32 image encoder scores the whole source frame. Repeated graphic
  hits confirm letterboxing. Half a second of look-ahead can preserve a
  graphic from the cut, even when its text takes a few frames to appear.
  The shot stays letterboxed until the next cut or confirmed subjects.
  A graphic that does not fill its shot must last at least one second, so a
  brief gap in detection does not flash a letterbox. In 4K video, buffer
  limits can still let a shorter one through.
- Before converting a local regular file, effective `--keep-text` also scans
  the lower 40% of the picture with OCR at each cut and about once per source
  second. Vertically adjacent lines with a common horizontal centre and
  different left edges qualify when both positions hold across three
  consecutive samples. The centre can be off to one side of the frame.
  Once a pair is confirmed, one sample is enough anywhere in the same clip for
  a single line, or for both lines of a pair, at the confirmed positions.
- A qualifying shot is letterboxed from its cut through its end, including
  subtitle gaps and late arrivals, even with a selected subject. A stretch of
  more than 15 seconds without subtitles inside a shot gets ordinary framing,
  because wipes and dissolves join separate shots without a cut. A plain shot of
  under a second between two qualifying shots stays letterboxed, so a blurred
  transition does not flash. A two-line
  position that no shot in the clip holds for about two seconds stays cropped
  when a subject is present. Successive subtitles can hold the same position.
  For other sources the converter prints a skip message and continues with
  the graphics check. On real 1080p footage with CoreML, the scan took
  5% to 18% of the conversion, usually about 12%.
- `--prioritize-text` uses the PaddleOCR thresholds frame by frame, including
  frames with selected subjects. It takes precedence when both flags are set.
- Effective `--keep-text` loads the quantized CLIP image encoder at startup.
  The first run downloads it and subsequent runs use the cache. CLIP runs on
  CPU and only scores frames that pass the text gate.

#### Tuning cut detection

The detector compares consecutive RGB thumbnails up to 160 pixels wide. It checks for a cut when similarity falls below `--cut-similarity` (default 0.4) after a score above `--cut-start` (default 0.8). Lowering the first threshold requires a larger visual change. Lowering the second allows cuts after more motion.

During motion, a score below 0.15 can also signal a cut if it falls below half the preceding score. This helps when something briefly blocks the camera. At the start of a clip, only a score below 0.15 triggers a cut before the detector has a motion baseline. After a cut from a stable shot, one more comparison can use `--cut-similarity` to catch a single-frame insert. The detector also checks whether shifting one thumbnail aligns it with the other. A strong match after a shift indicates a camera pan, so the current shot continues.

### 5. Advanced 3-Head Cropping

With `--use-stack-crop`, three spread-out faces can use a 9:10 pane for one
person and a 9:6 pane for the other two, with the left group on top. When equal
panes would show a whole face twice, a split that shows each face once takes
priority regardless of face sizes. Otherwise, similar sizes and spacing favor
the unequal split when all three faces fit. If neither unequal arrangement can
contain all three, the crop uses the standard equal panes.

The chosen arrangement stays through small changes in face size and spacing.
It changes when faces stop fitting, or when it shows a face twice and another
split shows each face once. If it shows a face twice, equal panes would be near
duplicates of each other, and one face has over three times the area of each
other face, a single crop replaces it. If one face is briefly lost, the usual
two-face rule applies until the third face returns. The arrangement is
remembered and checked again on return. Each cut starts a fresh choice.

### 6. Video Processing Strategies
- **History Smoothing Processor** (default) uses buffered detections to follow
  movement and ignore isolated changes.
- **Simple Smoothing Processor** (`--use-simple-smoothing`) compares each target
  with the previous crop and applies larger changes immediately.
- **No smoothing** (`--smooth-duration 0`) applies each target immediately.

### 7. Captions

Both caption modes require an audio track. Cue times are relative to the first displayed video frame. Land2Port trims earlier audio, pads late audio with silence and stops extraction at the end of the rendered video. A 20 ms threshold for inserting or dropping samples avoids hard corrections for small timestamp fluctuations.

`--captions-file` stages a copy as `transcript.srt` or `transcript.ass`. It runs locally and requires no API key. A nonblank SRT with no readable cue fails before video processing.

For `.ass`, supply UTF-8, with an optional BOM. The file controls words, line breaks, fonts, colours, inline highlighting and margins. Land2Port keeps the supplied Alignment and MarginV in boxed Single and Resize layouts. At 1080×1920, Single places the picture in rows [120, 1560) and the lower black border in rows [1560, 1920). Resize has its own picture bounds. SRT and Whisper captions use Land2Port's default style and sit in the bottom border in boxed layouts.

In a split layout, Land2Port centres the caption on the rendered seam. A cue spanning a layout change moves with the rendered frame. ASS uses centisecond timestamps. When consecutive frames are at least 11 ms apart, up to about 90 fps, placement changes on the first frame of the new layout. With closer frame times it may move one frame late. Positive gaps stay blank. A short word highlight can fall between frames. Keep the complete phrase in every consecutive event to keep it visible throughout. A one-centisecond overlap is resolved at the next cue's start.

Before video processing, Land2Port checks the script resolution, Events format, Dialogue and style references. A section after `[Events]`, an overlap longer than one centisecond, or a non-empty Dialogue Effect is an error. Override tags `\pos`, `\move`, `\an`, `\a`, `\org`, `\clip`, `\iclip`, `\p`, `\t`, `\fad`, `\fade`, `\k`, `\K`, `\kf` and `\ko` are refused. They can override placement or restart animation when a cue is split. Errors identify the caption file and the offending line where applicable.

Install the fonts named in style definitions and inline `\fn` tags. Land2Port verifies libass's selected face before processing video and reports missing fonts by name. A family name can resolve to a different weight in the same family. A missing individual glyph may use a fallback font.

## Output Structure

The tool creates a timestamped output directory. With `--add-captions`, the following files are produced:

```
runs/20241201_143022/
├── extracted_audio.mp4      # Audio aligned to the video timeline
├── compressed_audio.mp3     # Compressed audio for transcription
├── transcript.srt           # Source captions
├── transcript.ass           # Caller ASS or captions converted from SRT
├── positioned-captions.ass  # Captions split and positioned for burn-in
├── processed_video.mp4      # Cropped video without audio
├── captioned_video.mp4      # Video with burned-in captions
└── final_output.mp4         # Final video with audio
```

Nonblank local SRT and ASS runs also retain `positioned-captions.ass`. An empty or whitespace-only caption file delivers the video with aligned audio and skips burn-in.

With neither caption flag, the converter delivers silent video and skips audio extraction.

## Configuration

### Environment Variables

Set your OpenAI API key for transcription:
```bash
export OPENAI_API_KEY="your-api-key-here"
```

### Model Files

The tool automatically selects the appropriate model based on the `--object`, `--ver`, and `--scale` parameters. Available models in the `model/` directory include:

#### Face Detection Models
- `yolov6m-face.onnx` (v6 medium)
- `yolov6n-face.onnx` (v6 nano)
- `yolov8l-face.onnx` (v8 large)
- `yolov8m-face.onnx` (v8 medium)
- `yolov8n-face.onnx` (v8 nano)
- `yolov10n-face.onnx` (v10 nano)
- `yolov10s-face.onnx` (v10 small)
- `yolov10m-face.onnx` (v10 medium)
- `yolov10l-face.onnx` (v10 large)
- `yolov11n-face.onnx` (v11 nano)
- `yolov11s-face.onnx` (v11 small)
- `yolov11m-face.onnx` (v11 medium)
- `yolov11l-face.onnx` (v11 large)

#### Head Detection Models
- `v8-head-fp16.onnx` (v8 head detection)

#### Other Objects
For other objects like `person`, `car`, `motorcycle`, `truck`, `boat`, `sports ball`, `frisbee`, the tool uses the standard COCO-80 YOLO model with class filtering.

## Examples

[Worked command-line examples](docs/examples.md)

## Performance Tips

- **GPU Acceleration**: Use `--device cuda:0` or `--device coreml` for faster processing
- **Model Size**: Larger models (`--scale l`) provide better accuracy but slower processing
- **Headless Mode**: Use `--headless` for faster processing without GUI overhead
- **Smoothing Strategy**: 
  - Use `--use-simple-smoothing` for fastest processing with basic smoothing
  - Use history smoothing (default) for best quality with smooth transitions
- **Cut Detection**: Adjust `--cut-similarity` and `--cut-start` thresholds for your video content
- **Text Processing**: Use `--keep-text` for presentations, `--prioritize-text` for mixed content

## Dependencies

This project uses the following key dependencies:
- **usls**: Computer vision library with video processing capabilities
- **openai-api-rs**: OpenAI API client for transcription
- **image-compare**: Image similarity comparison for cut detection
- **ndarray**: Numerical computing for image processing
- **tokio**: Async runtime for transcription processing
- **argh**: Command-line argument parsing
- **chrono**: Date and time handling for output directories

## Troubleshooting

### Common Issues

1. **ffmpeg not found**: Install ffmpeg and ensure it's in your PATH
2. **CUDA errors**: On Linux, install the CUDA 13 toolkit and a compatible NVIDIA driver
3. **Memory issues**: Try using a smaller model scale (`--scale n` or `--scale s`)
4. **Transcription fails**: Check your OpenAI API key and internet connection
5. **Cut detection issues**: Adjust similarity thresholds based on your video content

### Debug Mode

Run with verbose output to debug issues:
```bash
RUST_LOG=debug cargo run --release -- --source video.mp4
```

## Contributing

Contributions are welcome! Please feel free to submit a Pull Request. For major changes, please open an issue first to discuss what you would like to change.

### Development Setup

1. Fork the repository
2. Create a feature branch: `git checkout -b feature/amazing-feature`
3. Make your changes and add tests
4. Run tests: `cargo test`
5. Commit your changes: `git commit -m 'Add amazing feature'`
6. Push to the branch: `git push origin feature/amazing-feature`
7. Open a Pull Request

## License

This project's **source code** is licensed under the MIT License - see the [LICENSE](LICENSE) file for details.

### Model weights & licensing

The source code is licensed under MIT. Model weights download at runtime under
their own upstream licenses. YOLO weights use
**AGPL-3.0** (Ultralytics-derived face/head models) and **GPL-3.0**
(YOLOv6 face). These copyleft terms can extend to applications and network
services built around the weights; commercial use of the Ultralytics-derived
models without releasing your app under AGPL requires an Ultralytics Enterprise
License. The PP-OCRv5 mobile detector uses Apache-2.0 and the Xenova CLIP
image encoder uses MIT. Face following uses the repackaged
[PINTO model zoo DEIMv2-Wholebody34 N export](https://huggingface.co/paulingalls/deimv2-wholebody34-n-onnx)
under Apache-2.0 and the DINOv3 license. See [NOTICE.md](NOTICE.md) for model attribution.

## Acknowledgments

- [USLS](https://github.com/paulingalls/usls) - Computer vision library
- [OpenAI Whisper](https://openai.com/research/whisper) - Speech recognition
- [YOLO](https://github.com/ultralytics/ultralytics) - Object detection models
- [YOLO-Face](https://github.com/akanametov/yolo-face) - Yolo Face detection

## Support

If you encounter any issues or have questions, please:
1. Check the [Issues](https://github.com/yourusername/land2port/issues) page
2. Create a new issue with detailed information about your problem
3. Include your system information and command used

---

**Made with ❤️ for content creators**
