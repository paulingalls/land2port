use argh::FromArgs;
use std::path::PathBuf;

#[derive(Debug)]
pub enum CaptionSource {
    Disabled,
    Api,
    Local(PathBuf),
}

/// YOLO Example
#[derive(FromArgs, Debug)]
pub struct Args {
    /// object type: face, head, sports ball, frisbee, person, car, truck, or boat
    #[argh(option, default = "String::from(\"face\")")]
    pub object: String,

    /// source: image, image folder, video stream
    #[argh(option, default = "String::from(\"./video/video1.mp4\")")]
    pub source: String,

    /// model dtype
    #[argh(option, default = "String::from(\"auto\")")]
    pub dtype: String,

    /// version
    #[argh(option, default = "11.0")]
    pub ver: f32,

    /// device: cuda, cpu, coreml
    #[argh(option, default = "String::from(\"cpu:0\")")]
    pub device: String,

    /// scale: n, s, m, l
    #[argh(option, default = "String::from(\"s\")")]
    pub scale: String,

    /// smooth percentage threshold
    #[argh(option, default = "7.5")]
    pub smooth_percentage: f32,

    /// smooth duration in seconds
    #[argh(option, default = "1.0")]
    pub smooth_duration: f32,

    /// minimum mid-shot split duration in seconds (default 3). Applies to
    /// history smoothing with --object face, following and --use-stack-crop.
    /// Skips a change between splits when the first split returns within the minimum.
    /// Can skip an opening split when the four-times area rule takes effect
    /// within the minimum. The side rule takes precedence when both apply and
    /// can preserve the opening split as a person walks out of frame.
    /// An opening split of two layout faces can use one fixed crop centred on the
    /// pair if both settle into one crop within the minimum and each side clips
    /// at most a quarter of the narrower face's width until then.
    /// During a refused split, follows the continuing subject while their face
    /// is partly in the single crop. Zero disables the minimum, the hold between
    /// splits, the opening-split check and following through refused splits.
    /// A longer --smooth-duration takes precedence for mid-shot admission. Each
    /// extra look-ahead frame uses width × height × 3 bytes of RGB storage, with no memory cap.
    #[argh(option, default = "3.0", from_str_fn(nonnegative_seconds))]
    pub min_split_duration: f64,

    /// minimum confidence for new subjects (default 0.75). Once
    /// a face's detections at this threshold span a quarter second, it can
    /// continue at two thirds of it, including after a gap of up to 0.25
    /// seconds measured from its last detection.
    #[argh(option, default = "0.75")]
    pub object_prob_threshold: f32,

    /// disable face continuation and DEIMv2-Wholebody34 N following.
    /// On CPU and CoreML, a lone or dominant person seen from behind can start
    /// following after a quarter second, until a face is followed in the shot.
    /// A followed face can continue by head or body. Confirmed graphics still
    /// letterbox with --keep-text. CUDA and TensorRT skip joint-model following.
    #[argh(switch)]
    pub no_follow: bool,

    /// drop detections smaller than this fraction of the largest detection's area
    /// (default 0.05, ~1/5 its linear size); filters incidental faces (book covers,
    /// distant bystanders) that would split the subject. 0 disables; sports balls exempt.
    #[argh(option, default = "0.05")]
    pub min_area_ratio: f32,

    /// cut similarity threshold (default: 0.4)
    #[argh(option, default = "0.4")]
    pub cut_similarity: f64,

    /// cut start threshold (default: 0.8)
    #[argh(option, default = "0.8")]
    pub cut_start: f64,

    /// use headless mode
    #[argh(switch)]
    pub headless: bool,

    /// enable stack crop. With face following, drop the smallest of exactly three
    /// faces from layout if the second-largest has at least six times its area.
    /// For two faces, including that remaining pair, frame only the larger if it
    /// has at least four times the area. In 11 of 12 logged shots with a typical
    /// ratio of 4:1 or above, the second face was in the background. A distant
    /// second person can be left out.
    /// For the same pair, frame only the larger if the smaller is less than a third
    /// as wide as it is tall and within 0.2% of the source width of either side.
    /// This leaves out a person mostly outside the picture. Across 134 logs, side
    /// face width-to-height ratios included 0.16, 0.18 and 0.28, then 0.40 and
    /// above. Whole faces are near 0.7.
    /// In every smoothing mode, if more than half of a face's width shows in
    /// both panes of a two-face split, each pane frames its own face. A pane can
    /// zoom in at 9:8 to exclude the other face. The original split stays if a
    /// pane would be under 60% of its full width or a face would fit too tightly.
    /// History smoothing holds a split through crossings shorter than a quarter of
    /// its window. Simple smoothing and --smooth-duration 0 choose layout per frame.
    #[argh(switch)]
    pub use_stack_crop: bool,

    /// use simple smoothing instead of history smoothing
    #[argh(switch)]
    pub use_simple_smoothing: bool,

    /// letterbox confirmed graphics without subjects and whole shots with burned-in
    /// subtitles. Before converting local regular files, sample low text about
    /// once per second and at cuts. A centred pair with different left edges
    /// must hold for three samples (about two seconds), or a line or pair must
    /// match a confirmed pair's position anywhere in the clip. Over 15 seconds
    /// without subtitles gets ordinary framing. A plain shot of under a second
    /// between two letterboxed ones is letterboxed too. Other sources
    /// skip the subtitle scan, which usually takes about a tenth of the
    /// conversion. --prioritize-text overrides this mode.
    #[argh(switch)]
    pub keep_text: bool,

    /// letterbox when text passes the area threshold, overriding --keep-text
    #[argh(switch)]
    pub prioritize_text: bool,

    /// text threshold: percentage of frame area covered by detected text (default: 0.008)
    #[argh(option, default = "0.008")]
    pub text_area_threshold: f32,

    /// text probability threshold: minimum confidence for text detections (default: 0.85)
    #[argh(option, default = "0.85")]
    pub text_prob_threshold: f32,

    /// add captions: extract audio, transcribe, burn captions, and recombine
    #[argh(switch)]
    pub add_captions: bool,

    /// burn captions from a local SRT or .ass file and keep the aligned source audio
    #[argh(option)]
    pub captions_file: Option<PathBuf>,

    /// output filepath: if set, move the final video to this location
    #[argh(option, default = "String::from(\"\")")]
    pub output_filepath: String,

    /// local-stage: copy the source to local disk before processing and write
    /// the output locally before copying to output-filepath, avoiding decode/
    /// encode directly over a network mount (e.g. GCS FUSE on Cloud Run)
    #[argh(switch)]
    pub local_stage: bool,
}

fn nonnegative_seconds(value: &str) -> Result<f64, String> {
    let seconds: f64 = value.parse().map_err(|_| "expected a finite nonnegative number")?;
    if seconds.is_finite() && seconds >= 0. {
        Ok(seconds)
    } else {
        Err("expected a finite nonnegative number".into())
    }
}

impl Args {
    pub fn caption_source(&self) -> anyhow::Result<CaptionSource> {
        match (self.add_captions, &self.captions_file) {
            (true, Some(_)) => anyhow::bail!("--captions-file conflicts with --add-captions"),
            (true, None) => Ok(CaptionSource::Api),
            (false, Some(path)) => Ok(CaptionSource::Local(path.clone())),
            (false, None) => Ok(CaptionSource::Disabled),
        }
    }
}
