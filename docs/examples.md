# Land2Port examples

### Convert a landscape interview to portrait
```bash
cargo run --release -- \
  --object face \
  --ver 11.0 \
  --scale s \
  --source interview.mp4 \
  --headless \
  --smooth-percentage 5.0 \
  --smooth-duration 2.0
```

### Process a two person interview with stacked crops
```bash
cargo run --release -- \
  --object face \
  --ver 11.0 \
  --scale s \
  --source group_shot.mp4 \
  --headless \
  --use-stack-crop \
  --smooth-percentage 8.0
```

### Process a three person interview with advanced cropping
```bash
cargo run --release -- \
  --object face \
  --ver 11.0 \
  --scale s \
  --source three_person.mp4 \
  --headless \
  --use-stack-crop \
  --smooth-percentage 8.0
```
**Note**: The tool automatically detects when 3 heads are similar in size and equally spaced, creating optimized crops with 9:6 and 9:10 aspect ratios that work together for the final 9:16 portrait video.

### High-quality processing with GPU acceleration
```bash
cargo run --release -- \
  --object face \
  --ver 11.0 \
  --scale l \
  --source high_quality.mp4 \
  --device cuda:0 \
  --headless
```

### Detect heads instead of faces
```bash
cargo run --release -- \
  --object head \
  --source interview.mp4 \
  --headless
```

### Detect other objects (person, car, motorcycle, etc.)
```bash
cargo run --release -- \
  --object person \
  --source street_scene.mp4 \
  --headless
```

### Detect motorcycles
```bash
cargo run --release -- \
  --object motorcycle \
  --source motorcycle_race.mp4 \
  --headless
```

### Process with cut detection and text preservation
```bash
cargo run --release -- \
  --object face \
  --source presentation.mp4 \
  --headless \
  --cut-similarity 0.2 \
  --cut-start 0.6 \
  --keep-text \
  --text-area-threshold 0.009 \
  --text-prob-threshold 0.85
```

### Process with prioritized text detection
```bash
cargo run --release -- \
  --object face \
  --source presentation.mp4 \
  --headless \
  --prioritize-text \
  --text-area-threshold 0.009 \
  --text-prob-threshold 0.85
```

### Specify custom output filepath
```bash
cargo run --release -- \
  --object face \
  --source input.mp4 \
  --headless \
  --output-filepath ./my_custom_output.mp4
```

### Use simple smoothing for faster processing
```bash
cargo run --release -- \
  --object face \
  --source video.mp4 \
  --headless \
  --use-simple-smoothing \
  --smooth-percentage 15.0
```
