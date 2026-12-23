use crate::video_processor::VideoProcessor;
use anyhow::{Context, Result};
use chrono::Local;
use cli::CaptionSource;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

mod ass_captions;
mod audio;
mod caption_layout;
mod cli;
#[cfg(test)]
mod cli_tests;
mod config;
mod crop;
mod followed_faces;
mod graphics;
mod history;
mod history_smoothing_video_processor;
mod image;
mod inference;
mod joint_model;
mod metrics;
mod simple_smoothing_video_processor;
mod still_faces;
mod subtitles;
mod transcript;
mod video_processor;
mod video_processor_utils;
mod video_sink;
mod video_source;

/// Validates that `--source` refers to something we can read before doing any
/// work, so a typo fails fast with a clear message instead of a cryptic ffmpeg
/// or DataLoader error after the run directory has already been created.
/// Network/stream sources (containing `://`) are assumed valid and not checked.
fn validate_source(source: &str) -> Result<()> {
    if source.contains("://") {
        return Ok(());
    }
    if !Path::new(source).exists() {
        anyhow::bail!("source video not found: {source}");
    }
    Ok(())
}

/// Creates a timestamped output directory and returns its absolute path.
/// Uses LAND2PORT_RUNS_DIR if set (e.g. /app/runs in the container), else cwd/runs.
fn create_output_dir() -> Result<String> {
    let timestamp = Local::now().format("%Y%m%d_%H%M%S_%f").to_string();
    let base: PathBuf = match env::var("LAND2PORT_RUNS_DIR") {
        Ok(d) => PathBuf::from(d),
        Err(_) => env::current_dir()
            .context("Getting current working directory")?
            .join("runs"),
    };
    let output_dir = base.join(timestamp.as_str());
    let output_dir_str = output_dir.to_string_lossy().into_owned();
    fs::create_dir_all(&output_dir)
        .with_context(|| format!("Creating output directory {}", output_dir.display()))?;
    Ok(output_dir_str)
}

/// Explicitly fsync a file so that GCS FUSE (or any other FUSE filesystem)
/// flushes its write-back cache to the remote store before the process exits.
fn sync_output_file(path: &str) -> Result<()> {
    // Open with write access: Windows FlushFileBuffers (sync_all) is denied on a
    // read-only handle. Does not truncate the file.
    let f = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .with_context(|| format!("Opening output file for fsync: {}", path))?;
    f.sync_all()
        .with_context(|| format!("Fsyncing output file: {}", path))?;
    println!("Output file synced: {}", path);
    Ok(())
}

/// Copy a file to a destination path, creating parent dirs. Uses io::copy for
/// compatibility with FUSE (e.g. GCS) where fs::copy can fail. Source should be
/// an absolute path so it resolves regardless of cwd.
fn copy_to_output(source: &str, dest: &str) -> Result<()> {
    let source_path = Path::new(source);
    let dest_path = Path::new(dest);

    if !source_path.exists() {
        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        anyhow::bail!(
            "Source file does not exist: {}\n  Current working directory: {}\n  (Use absolute paths for output so cwd changes do not break the copy.)",
            source_path.display(),
            cwd.display()
        );
    }
    let meta = fs::metadata(source_path).with_context(|| format!("Stat source file {}", source))?;
    println!(
        "Copying source {} ({}) to {}",
        source_path.display(),
        human_size(meta.len()),
        dest
    );

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Creating destination directory {}", parent.display()))?;
    }
    let mut src_file =
        fs::File::open(source_path).with_context(|| format!("Opening source file {}", source))?;
    let mut dest_file = fs::File::create(dest_path)
        .with_context(|| format!("Creating destination file {}", dest))?;
    io::copy(&mut src_file, &mut dest_file)
        .with_context(|| format!("Copying {} to {}", source, dest))?;
    dest_file
        .sync_all()
        .with_context(|| format!("Fsyncing destination file {}", dest))?;
    Ok(())
}

fn human_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    if bytes >= GB {
        format!("{:.1} GiB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MiB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KiB", bytes as f64 / KB as f64)
    } else {
        format!("{} B", bytes)
    }
}

fn captions_are_blank(bytes: &[u8]) -> bool {
    let (bytes, little_endian) = match bytes {
        [0xff, 0xfe, bytes @ ..] => (bytes, true),
        [0xfe, 0xff, bytes @ ..] => (bytes, false),
        _ => {
            let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
            return std::str::from_utf8(text).is_ok_and(|text| text.trim().is_empty());
        }
    };
    let (units, remainder) = bytes.as_chunks::<2>();
    let units = units.iter().map(|&unit| {
        if little_endian {
            u16::from_le_bytes(unit)
        } else {
            u16::from_be_bytes(unit)
        }
    });
    remainder.is_empty()
        && char::decode_utf16(units).all(|character| character.is_ok_and(char::is_whitespace))
}

fn validate_captions(staged: &str, original: &Path) -> Result<()> {
    let check = Command::new("ffmpeg")
        .args([
            "-v", "error", "-xerror", "-format_whitelist", "srt", "-i", staged,
            "-map", "0:s:0", "-f", "srt", "-",
        ])
        .output()
        .with_context(|| format!("Running ffmpeg to read captions from {}", original.display()))?;
    if !check.status.success() || check.stdout.trim_ascii().is_empty() {
        anyhow::bail!(
            "{}: no readable SRT cue found\n{}",
            original.display(),
            String::from_utf8_lossy(&check.stderr).trim_end()
        );
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args: cli::Args = argh::from_env();
    let caption_source = args.caption_source()?;
    metrics::init();

    // Fail fast on a missing source before creating run dirs or extracting audio.
    validate_source(&args.source)?;
    let local_captions = match &caption_source {
        CaptionSource::Local(path) => {
            let bytes = fs::read(path)
                .with_context(|| format!("Reading captions file {}", path.display()))?;
            Some((path, bytes))
        }
        _ => None,
    };

    let cwd = env::current_dir().context("Getting current working directory")?;
    println!("Working directory: {}", cwd.display());

    // Create timestamped output directory (absolute path)
    let output_dir = create_output_dir()?;
    println!("Created output directory: {}", output_dir);
    let srt_path = format!("{}/transcript.srt", output_dir);
    let ass_path = format!("{output_dir}/transcript.ass");
    let mut styled = false;
    let mut caller_ass = None;
    if let Some((path, bytes)) = &local_captions {
        styled = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("ass"));
        let blank = captions_are_blank(bytes);
        if styled && !blank {
            caller_ass = Some(ass_captions::validate(bytes)
                .with_context(|| format!("Invalid ASS captions in {}", path.display()))?);
        }
        // The subtitles filter interprets colons and quotes in the supplied path.
        let staged = if styled { &ass_path } else { &srt_path };
        fs::write(staged, bytes).with_context(|| format!("Staging captions in {staged}"))?;
        if !styled && !blank {
            validate_captions(&srt_path, path)?;
        }
    }

    // Local-staging: copy the source onto local disk (the output_dir lives on the
    // container's local fs) so decode reads from local storage instead of a
    // network mount. Output is likewise written locally and copied back at the
    // end (handled by the non-direct-write path below).
    if args.local_stage && !args.source.is_empty() {
        let ext = Path::new(&args.source)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mp4");
        let staged_source = format!("{}/staged_input.{}", output_dir, ext);
        metrics::time("stage_in", || copy_to_output(&args.source, &staged_source))?;
        println!("Staged source locally: {}", staged_source);
        args.source = staged_source;
    }

    // When output_filepath is set and we're not adding captions, write directly
    // there so we avoid the copy step and any temp-file behavior in the video
    // library (usls) that can leave the file missing at the expected temp path
    // (e.g. on GCS FUSE). With --local-stage we deliberately skip this direct
    // write so the encode goes to local disk first.
    let processed_video =
        if matches!(caption_source, CaptionSource::Disabled)
            && !args.output_filepath.is_empty()
            && !args.local_stage
        {
            if let Some(parent) = Path::new(&args.output_filepath).parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("Creating output directory {}", parent.display()))?;
            }
            println!(
                "Writing processed video directly to: {}",
                args.output_filepath
            );
            args.output_filepath.clone()
        } else {
            format!("{}/processed_video.mp4", output_dir)
        };

    // Choose processor based on object type and smoothing preference
    let processed = metrics::time("process_video", || {
        if args.use_simple_smoothing {
            let mut processor =
                simple_smoothing_video_processor::SimpleSmoothingVideoProcessor::new();
            processor.process_video(&args, &processed_video)
        } else {
            let mut processor =
                history_smoothing_video_processor::HistorySmoothingVideoProcessor::new();
            processor.process_video(&args, &processed_video)
        }
    })?;

    if !matches!(caption_source, CaptionSource::Disabled) {
        audio::check_ffmpeg_installed()?;

        let extracted_audio = format!("{}/extracted_audio.mp4", output_dir);

        metrics::time("audio_extract", || {
            audio::extract_audio(
                &args.source,
                &extracted_audio,
                processed.origin,
                audio::video_duration(&processed_video)?,
            )
        })?;
        println!("Audio extracted successfully to: {}", extracted_audio);

        if matches!(caption_source, CaptionSource::Api) {
            let compressed_audio = format!("{}/compressed_audio.mp3", output_dir);
            metrics::time("audio_compress", || {
                audio::compress_to_mp3(&extracted_audio, &compressed_audio)
            })?;
            println!("Audio compressed to MP3: {}", compressed_audio);

            println!("Transcribing audio to: {}", srt_path);
            let transcript_config = transcript::TranscriptConfig::default();
            let transcribe_start = std::time::Instant::now();
            transcript::transcribe_audio(
                Path::new(&compressed_audio),
                Path::new(&srt_path),
                &transcript_config,
            )
            .await?;
            metrics::record("transcribe", transcribe_start.elapsed());
            println!("Transcription completed successfully");
        }

        let staged = if styled { &ass_path } else { &srt_path };
        let captions = fs::read(staged).with_context(|| format!("Reading captions from {staged}"))?;
        let captioned_video = if captions_are_blank(&captions) {
            processed_video
        } else {
            let captioned_video = format!("{}/captioned_video.mp4", output_dir);
            println!("Burning captions into video...");
            metrics::time("burn_captions", || {
                let positioned = format!("{output_dir}/positioned-captions.ass");
                let converted;
                let (document, style) = if let Some(document) = caller_ass {
                    (document, None)
                } else {
                    let status = Command::new("ffmpeg")
                        .args(["-v", "error", "-format_whitelist", "srt", "-i", &srt_path, &ass_path])
                        .status()
                        .context("converting SRT captions to ASS")?;
                    anyhow::ensure!(status.success(), "converting SRT captions to ASS failed: {status}");
                    converted = fs::read_to_string(&ass_path).context("reading converted ASS captions")?;
                    let document = caption_layout::AssDocument::parse(&converted, false)?;
                    (document, Some(audio::CaptionStyle::default()))
                };
                processed.caption_layout.write_ass(document, Path::new(&positioned))?;
                audio::burn_captions(&processed_video, &positioned, &captioned_video, style)
            })?;
            println!("Captions burned successfully");
            captioned_video
        };

        let final_video = format!("{}/final_output.mp4", output_dir);
        println!("Adding audio to video...");
        metrics::time("combine_av", || {
            audio::combine_video_audio(&captioned_video, &extracted_audio, &final_video)
        })?;
        println!(
            "Audio added successfully. Final video saved to: {}",
            final_video
        );

        if !args.output_filepath.is_empty() {
            metrics::time("stage_out", || {
                copy_to_output(&final_video, &args.output_filepath)
            })?;
            println!(
                "Final video copied successfully to: {}",
                args.output_filepath
            );
        }
        // Ensure the output is flushed to GCS before exiting
        let final_path = if !args.output_filepath.is_empty() {
            &args.output_filepath
        } else {
            &final_video
        };
        sync_output_file(final_path)?;
    } else {
        println!("Processed video saved to: {}", processed_video);

        // Copy only when we wrote to a temp path and a destination is set; the
        // direct-write path above already wrote straight to output_filepath.
        if !args.output_filepath.is_empty() && processed_video != args.output_filepath {
            metrics::time("stage_out", || {
                copy_to_output(&processed_video, &args.output_filepath)
            })?;
            println!(
                "Processed video copied successfully to: {}",
                args.output_filepath
            );
        }
        // Ensure the output is flushed to GCS before exiting
        let final_path = if !args.output_filepath.is_empty() {
            &args.output_filepath
        } else {
            &processed_video
        };
        sync_output_file(final_path)?;
    }

    // Write the performance report next to the run artifacts, and (when an
    // output filepath is set) next to the delivered video so benchmark tooling
    // can fetch it.
    let run_metrics = format!("{}/metrics.json", output_dir);
    let mut metrics_paths: Vec<&str> = vec![&run_metrics];
    let delivered_metrics;
    if !args.output_filepath.is_empty() {
        delivered_metrics = format!("{}.metrics.json", args.output_filepath);
        metrics_paths.push(&delivered_metrics);
    }
    metrics::write_report(&metrics_paths)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_source_missing_path_errors() {
        assert!(validate_source("/no/such/file/really.mp4").is_err());
    }

    #[test]
    fn test_validate_source_existing_path_ok() {
        let path = std::env::temp_dir().join("land2port_validate_source_test.tmp");
        fs::write(&path, b"x").unwrap();
        let result = validate_source(path.to_str().unwrap());
        let _ = fs::remove_file(&path);
        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_source_url_is_skipped() {
        assert!(validate_source("rtsp://example.com/stream").is_ok());
        assert!(validate_source("http://example.com/video.mp4").is_ok());
    }
}
