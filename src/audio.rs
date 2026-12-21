use anyhow::{Context, Result};
use std::process::Command;

/// Configuration options for caption styling and positioning
#[derive(Debug, Clone)]
pub struct CaptionStyle {
    /// Font size in pixels
    pub font_size: u32,
    /// Font color in hex format (e.g., "FFFFFF" for white)
    pub font_color: String,
    /// Font name (e.g., "Arial", "Helvetica")
    pub font_name: String,
    /// Horizontal alignment: "left", "center", or "right"
    pub h_align: String,
    /// Margin from bottom in pixels
    pub margin_bottom: u32,
    /// Background color in hex format (e.g., "000000" for black)
    pub bg_color: Option<String>,
    /// Background opacity (0.0 to 1.0)
    pub bg_opacity: Option<f32>,
    /// Outline color in hex format (e.g., "000000" for black)
    pub outline_color: Option<String>,
    /// Outline thickness in pixels
    pub outline_thickness: Option<u32>,
    /// Shadow color in hex format (e.g., "000000" for black)
    pub shadow_color: Option<String>,
    /// Shadow distance in pixels
    pub shadow_distance: Option<u32>,
}

impl Default for CaptionStyle {
    fn default() -> Self {
        Self {
            font_size: 8,
            font_color: "FFFFFF".to_string(),
            font_name: "Arial".to_string(),
            h_align: "center".to_string(),
            margin_bottom: 20, // 20 pixels from bottom
            bg_color: None,
            bg_opacity: None,
            outline_color: Some("000000".to_string()),
            outline_thickness: Some(1),
            shadow_color: None,
            shadow_distance: None,
        }
    }
}

/// Align audio to the first displayed video frame. Materialize gaps as
/// silence so the MP3 sent for transcription uses the same clock as playback.
pub fn extract_audio(
    video_path: &str,
    output_path: &str,
    video_origin: f64,
    duration: f64,
) -> Result<()> {
    // Ignore millisecond timestamp jitter while preserving larger gaps.
    let filter = format!(
        "asetpts=PTS-({video_origin:.12})/TB,atrim=start=0:end={duration},aresample=async=1:first_pts=0:min_hard_comp=0.02"
    );
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-copyts",
            "-i",
            video_path,
            "-vn",
            "-sn",
            "-dn",
            "-af",
            &filter,
            "-c:a",
            "aac",
            output_path,
        ])
        .status()
        .context("Failed to execute ffmpeg command")?;

    if !status.success() {
        anyhow::bail!("ffmpeg command failed with status: {}", status);
    }

    Ok(())
}

/// Checks if ffmpeg is installed and available in the system
pub fn check_ffmpeg_installed() -> Result<()> {
    let status = Command::new("ffmpeg")
        .arg("-version")
        .status()
        .context("Failed to execute ffmpeg command. Is ffmpeg installed?")?;

    if !status.success() {
        anyhow::bail!("ffmpeg is not properly installed");
    }

    Ok(())
}

/// Burns SRT captions into a video file using ffmpeg with customizable styling
pub fn burn_captions(
    video_path: &str,
    srt_path: &str,
    output_path: &str,
    style: Option<CaptionStyle>,
) -> Result<()> {
    let style = style.unwrap_or_default();

    // Build the subtitle filter string with styling options
    let mut filter_str = format!(
        "subtitles={}:force_style='FontName={},FontSize={},PrimaryColour=&H{},Alignment={},MarginV={}",
        srt_path,
        style.font_name,
        style.font_size,
        style.font_color,
        match style.h_align.as_str() {
            "left" => "1",
            "center" => "2",
            "right" => "3",
            _ => "1",
        },
        style.margin_bottom
    );

    // Determine BorderStyle based on what's specified (check before moving values)
    let has_background = style.bg_color.is_some() || style.bg_opacity.is_some();
    let has_outline = style.outline_color.is_some() || style.outline_thickness.is_some();
    let has_shadow = style.shadow_color.is_some() || style.shadow_distance.is_some();

    // Add background color and opacity if specified
    if let (Some(bg_color), Some(opacity)) = (style.bg_color, style.bg_opacity) {
        // Convert opacity to hex (0-255)
        let opacity_hex = format!("{:02X}", (opacity * 255.0) as u8);
        // Format background color with opacity
        let bg_color_with_opacity = format!("{}{}", opacity_hex, bg_color);

        filter_str.push_str(&format!(",BackColour=&H{}", bg_color_with_opacity));
    }

    // Add outline color and thickness if specified
    if let Some(outline_color) = style.outline_color {
        filter_str.push_str(&format!(",OutlineColour=&H{}", outline_color));
    }

    if let Some(outline_thickness) = style.outline_thickness {
        filter_str.push_str(&format!(",Outline={}", outline_thickness));
    }

    // Add shadow color and distance if specified
    if let Some(shadow_color) = style.shadow_color {
        filter_str.push_str(&format!(",ShadowColour=&H{}", shadow_color));
    }

    if let Some(shadow_distance) = style.shadow_distance {
        filter_str.push_str(&format!(",Shadow={}", shadow_distance));
    }

    let border_style = match (has_background, has_outline, has_shadow) {
        (true, _, _) => 3,
        (false, true, true) => 1,
        (false, true, false) => 1,
        (false, false, true) => 1,
        (false, false, false) => 0,
    };

    filter_str.push_str(&format!(",BorderStyle={}", border_style));
    filter_str.push('\'');

    println!("filter_str: {}", filter_str);

    // Preserve timestamp gaps through the subtitle filter and keep the
    // final track duration on the same presentation clock as the crop.
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-i",
            video_path,
            "-vf",
            &filter_str,
            "-fps_mode",
            "passthrough",
            "-enc_time_base:v",
            "demux",
            "-bf",
            "0",
            "-c:a",
            "copy", // Copy audio stream without re-encoding
            output_path,
        ])
        .status()
        .context("Failed to execute ffmpeg command to burn captions")?;

    if !status.success() {
        anyhow::bail!("ffmpeg command failed with status: {}", status);
    }

    Ok(())
}

pub fn video_duration(video_path: &str) -> Result<f64> {
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=duration",
            "-of",
            "csv=p=0",
            video_path,
        ])
        .output()
        .context("probing video duration")?;
    anyhow::ensure!(
        probe.status.success(),
        "could not probe video: {}",
        String::from_utf8_lossy(&probe.stderr)
    );
    let duration: f64 = std::str::from_utf8(&probe.stdout)?.trim().parse()?;
    anyhow::ensure!(
        duration.is_finite() && duration > 0.,
        "invalid video duration: {duration}"
    );
    Ok(duration)
}

/// Combines a video file with an audio file into a new video file
pub fn combine_video_audio(video_path: &str, audio_path: &str, output_path: &str) -> Result<()> {
    // Limit only the audio input. With -shortest, an early audio EOF also
    // discards video frames, including frames still queued for reordering.
    let duration = video_duration(video_path)?.to_string();
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-i",
            video_path,
            "-t",
            &duration,
            "-i",
            audio_path,
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-c",
            "copy",
            output_path,
        ])
        .status()
        .context("Failed to execute ffmpeg command to combine video and audio")?;

    if !status.success() {
        anyhow::bail!("ffmpeg command failed with status: {}", status);
    }

    Ok(())
}

/// Compresses an audio file from MP4 format to MP3 format using ffmpeg
pub fn compress_to_mp3(input_path: &str, output_path: &str) -> Result<()> {
    let status = Command::new("ffmpeg")
        .args([
            "-i",
            input_path,
            "-v",
            "error",
            "-vn", // Disable video
            "-acodec",
            "libmp3lame", // Use MP3 codec
            "-q:a",
            "6", // Set quality (2 is high quality, range is 0-9 where lower is better)
            output_path,
        ])
        .status()
        .context("Failed to execute ffmpeg command to compress audio")?;

    if !status.success() {
        anyhow::bail!("ffmpeg command failed with status: {}", status);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ffmpeg(args: &[&str]) {
        let output = Command::new("ffmpeg")
            .args(["-v", "error"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn tone_onset(path: &str) -> f64 {
        let samples = Command::new("ffmpeg")
            .args([
                "-v", "error", "-i", path, "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f",
                "s16le", "-",
            ])
            .output()
            .unwrap();
        assert!(samples.status.success());
        let index = samples
            .stdout
            .as_chunks::<2>()
            .0
            .iter()
            .position(|s| i16::from_le_bytes(*s).unsigned_abs() > 800)
            .unwrap();
        index as f64 / 48000.
    }

    #[test]
    fn extraction_ignores_timestamp_jitter_but_preserves_audio_gaps() {
        let dir = tempfile::tempdir().unwrap();
        // The first tone starts at 500 ms. Shift the timestamps halfway through
        // the leading silence by 2 ms (jitter) or 50 ms (a real gap).
        for (samples, expected) in [(96, 0.5), (2400, 0.55)] {
            let source = dir.path().join(format!("{samples}.nut"));
            let audio = dir.path().join(format!("{samples}.mp4"));
            ffmpeg(&[
                "-f",
                "lavfi",
                "-i",
                "sine=sample_rate=48000:duration=0.5",
                "-af",
                &format!(r"adelay=500:all=1,asetpts=PTS+{samples}*gte(T\,0.25)"),
                "-c:a",
                "pcm_s16le",
                source.to_str().unwrap(),
            ]);
            let path = audio.to_str().unwrap();
            extract_audio(source.to_str().unwrap(), path, 0., 1.2).unwrap();
            let onset = tone_onset(path);
            assert!((onset - expected).abs() < 0.001, "tone began at {onset}");
        }
    }

    #[test]
    fn extraction_uses_the_default_track_and_stops_with_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("tracks.mkv");
        let audio = dir.path().join("audio.mp4");
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "sine=sample_rate=48000:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=sample_rate=48000:duration=2",
            "-map",
            "0:a",
            "-map",
            "1:a",
            "-filter:a:1",
            "adelay=250:all=1",
            "-disposition:a:0",
            "0",
            "-disposition:a:1",
            "default",
            "-c:a",
            "pcm_s16le",
            source.to_str().unwrap(),
        ]);
        let path = audio.to_str().unwrap();
        extract_audio(source.to_str().unwrap(), path, 0., 1.).unwrap();
        assert!((tone_onset(path) - 0.25).abs() < 0.002);
        let samples = Command::new("ffmpeg")
            .args(["-v", "error", "-i", path, "-f", "s16le", "-"])
            .output()
            .unwrap();
        assert!(samples.status.success());
        assert!(samples.stdout.len().abs_diff(48000 * 2) < 2048);
    }

    #[test]
    fn captions_preserve_frame_times_and_audio_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
        let video = path("processed.mp4");
        let srt = path("local.srt");
        let burned = path("captioned.mp4");
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:00,900\nSync\n").unwrap();
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=180x320:rate=10:duration=1",
            "-vf",
            r"setpts=PTS+3*gte(N\,5)+2*gte(N\,9)",
            "-fps_mode",
            "passthrough",
            "-c:v",
            "libx264",
            "-bf",
            "0",
            &video,
        ]);
        burn_captions(&video, &srt, &burned, None).unwrap();
        let times = |path: &str| {
            let output = Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-select_streams",
                    "v:0",
                    "-show_entries",
                    "packet=pts_time,duration_time:stream=duration",
                    "-of",
                    "csv=p=0",
                    path,
                ])
                .output()
                .unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout).unwrap()
        };
        assert_eq!(times(&burned), times(&video));
        // The tone begins 500 ms into the audio. The source video starts at 2 s.
        for (start, expected) in [(1.75, 0.25), (2.25, 0.75)] {
            let source = path(&format!("source-{start}.mov"));
            let audio = path(&format!("audio-{start}.mp4"));
            let mp3 = path(&format!("transcript-{start}.mp3"));
            let output = path(&format!("final-{start}.mp4"));
            ffmpeg(&[
                "-f",
                "lavfi",
                "-i",
                "color=size=320x180:rate=10:duration=1.5",
                "-f",
                "lavfi",
                "-i",
                "sine=sample_rate=48000:duration=1",
                "-vf",
                "setpts=PTS+2/TB",
                "-af",
                &format!("adelay=500:all=1,asetpts=PTS+{start}/TB"),
                "-fps_mode",
                "passthrough",
                "-c:a",
                "pcm_s16le",
                &source,
            ]);
            let frames = crate::video_source::VideoSource::open(&source, 3).unwrap();
            let origin = frames.next_batch().unwrap().unwrap().origin.unwrap() as f64
                * f64::from(frames.time_base);
            assert_eq!(origin, 2.);
            extract_audio(&source, &audio, origin, video_duration(&video).unwrap()).unwrap();
            compress_to_mp3(&audio, &mp3).unwrap();
            combine_video_audio(&burned, &audio, &output).unwrap();
            assert_eq!(times(&output), times(&video));
            for file in [&mp3, &output] {
                let actual = tone_onset(file);
                assert!(
                    (actual - expected).abs() < 0.002,
                    "{file} tone at {actual}, expected {expected}"
                );
            }
        }
    }

    #[test]
    fn audio_mux_keeps_all_video_frames_and_limits_long_audio() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
        let generate = |source: &str, output: &str| {
            assert!(
                Command::new("ffmpeg")
                    .args(["-v", "error", "-f", "lavfi", "-i", source, output])
                    .status()
                    .unwrap()
                    .success()
            );
        };
        let video = path("video.mp4");
        generate("testsrc2=size=180x320:rate=12:duration=1", &video);
        for length in ["0.25", "1", "2"] {
            let audio = path(&format!("{length}.m4a"));
            let output = path(&format!("{length}.mp4"));
            generate(&format!("sine=sample_rate=48000:duration={length}"), &audio);
            combine_video_audio(&video, &audio, &output).unwrap();
            let probe = Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-count_frames",
                    "-show_entries",
                    "stream=duration,nb_read_frames",
                    "-of",
                    "csv=p=0",
                    &output,
                ])
                .output()
                .unwrap();
            assert!(probe.status.success());
            let streams = String::from_utf8(probe.stdout).unwrap();
            let mut streams = streams.lines();
            assert_eq!(streams.next(), Some("1.000000,12"), "audio length {length}");
            let duration: f64 = streams
                .next()
                .unwrap()
                .split(',')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            // Stream copy can retain the final AAC packet across the video boundary.
            assert!((duration - length.parse::<f64>().unwrap().min(1.)).abs() <= 1024. / 48000.);
        }
    }
}
