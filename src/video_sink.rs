use crate::caption_layout::{CaptionLayout, Placement};
use crate::metrics;
use crate::video_source::Timing;
use anyhow::{Context, Result};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Instant;
use usls::{Image, Key, Viewer};
use video_rs::ffmpeg::{
    self, Packet, Rational, codec, encoder, format, frame, picture, software::scaling,
};

/// One encode request: the cropped frame's RGB24 bytes plus its dimensions.
struct EncodeMsg {
    w: usize,
    h: usize,
    data: Vec<u8>,
    timing: Timing,
}

// video-rs's high-level encoder does not expose packet duration. MP4 needs
// the last sample's duration even though there is no next timestamp.
struct Encoder {
    output: format::context::Output,
    codec: encoder::Video,
    stream_time_base: Rational,
    scaler: scaling::Context,
    rgb: frame::Video,
    frame_index: usize,
    pending: VecDeque<Timing>,
}

impl Encoder {
    fn new(
        path: &std::path::Path,
        w: u32,
        h: u32,
        rate: Rational,
        time_base: Rational,
    ) -> Result<Self> {
        use format::Pixel::{RGB24, YUV420P};

        let mut output = format::output(path)?;
        let h264 = encoder::find_by_name("libx264")
            .or_else(|| encoder::find(codec::Id::H264))
            .context("no H.264 encoder available")?;
        let mut video = codec::Context::new_with_codec(h264).encoder().video()?;
        video.set_width(w);
        video.set_height(h);
        video.set_format(YUV420P);
        video.set_frame_rate(Some(rate));
        video.set_time_base(time_base);
        // MP4 derives track length from decode times. Reordering can hide
        // a gap near EOF and make players stop before the last presentation.
        video.set_max_b_frames(0);
        if output
            .format()
            .flags()
            .contains(format::Flags::GLOBAL_HEADER)
        {
            video.set_flags(codec::Flags::GLOBAL_HEADER);
        }
        let codec = video.open()?;
        let mut stream = output.add_stream(h264)?;
        stream.set_parameters(&codec);
        stream.set_time_base(codec.time_base());
        stream.set_avg_frame_rate(rate);
        output.write_header()?;
        // The muxer can change the stream time base when writing the header.
        let stream_time_base = output
            .stream(0)
            .context("missing output stream")?
            .time_base();
        Ok(Self {
            output,
            codec,
            stream_time_base,
            scaler: scaling::Context::get(RGB24, w, h, YUV420P, w, h, scaling::Flags::empty())?,
            rgb: frame::Video::new(RGB24, w, h),
            frame_index: 0,
            pending: VecDeque::new(),
        })
    }

    fn encode(&mut self, msg: EncodeMsg) -> Result<()> {
        anyhow::ensure!(
            (msg.w, msg.h) == (self.rgb.width() as usize, self.rgb.height() as usize),
            "output dimensions changed during encoding"
        );
        let stride = self.rgb.stride(0);
        let row_bytes = msg.w * 3;
        for (dst, src) in self
            .rgb
            .data_mut(0)
            .chunks_mut(stride)
            .zip(msg.data.chunks_exact(row_bytes))
        {
            dst[..row_bytes].copy_from_slice(src);
        }
        let mut yuv = frame::Video::empty();
        self.scaler.run(&self.rgb, &mut yuv)?;
        yuv.set_pts(Some(msg.timing.pts));
        self.pending.push_back(msg.timing);
        yuv.set_kind(if self.frame_index.is_multiple_of(12) {
            picture::Type::I
        } else {
            picture::Type::None
        });
        self.codec.send_frame(&yuv)?;
        self.frame_index += 1;
        self.drain(false)
    }

    fn drain(&mut self, flushing: bool) -> Result<()> {
        let mut packet = Packet::empty();
        loop {
            match self.codec.receive_packet(&mut packet) {
                Ok(()) => {
                    packet.set_stream(0);
                    let timing = self
                        .pending
                        .pop_front()
                        .context("unexpected encoded frame")?;
                    anyhow::ensure!(
                        packet.pts() == Some(timing.pts),
                        "encoder changed presentation time"
                    );
                    packet.set_duration(timing.duration);
                    packet.rescale_ts(self.codec.time_base(), self.stream_time_base);
                    packet.write_interleaved(&mut self.output)?;
                }
                Err(ffmpeg::Error::Other {
                    errno: ffmpeg::error::EAGAIN,
                }) if !flushing => return Ok(()),
                Err(ffmpeg::Error::Eof) if flushing => return Ok(()),
                Err(err) => return Err(err.into()),
            }
        }
    }

    fn finish(&mut self) -> Result<()> {
        self.codec.send_eof()?;
        self.drain(true)?;
        anyhow::ensure!(self.pending.is_empty(), "encoder lost frames");
        self.output.write_trailer()?;
        Ok(())
    }
}

/// Preview stays on the main thread. A bounded FIFO lets encoding overlap
/// detection while keeping all FFmpeg state on the worker thread.
pub struct VideoSink {
    times: VecDeque<Timing>,
    layouts: CaptionLayout,
    viewer: Viewer<'static>,
    tx: Option<SyncSender<EncodeMsg>>,
    handle: Option<JoinHandle<Result<()>>>,
    frame_index: usize,
}

impl VideoSink {
    pub fn new(saveout: impl Into<PathBuf>, rate: Rational, time_base: Rational) -> Self {
        let saveout = saveout.into();
        // Bounded so a slow encoder applies backpressure rather than letting
        // in-flight frames (each ~6 MB at 1080x1920) grow unbounded in RAM.
        let (tx, rx) = sync_channel::<EncodeMsg>(8);

        let handle = std::thread::spawn(move || -> Result<()> {
            let mut encoder: Option<Encoder> = None;

            while let Ok(msg) = rx.recv() {
                let start = Instant::now();
                if encoder.is_none() {
                    encoder = Some(
                        Encoder::new(&saveout, msg.w as u32, msg.h as u32, rate, time_base)
                            .context("creating video encoder")?,
                    );
                }
                encoder
                    .as_mut()
                    .unwrap()
                    .encode(msg)
                    .context("encoding video frame")?;
                metrics::record("encode_write", start.elapsed());
                metrics::inc("frames_written", 1);
            }

            // Sender dropped → no more frames; finalize the container (the mp4
            // moov-atom write/seek happens here).
            if let Some(mut enc) = encoder.take() {
                let start = Instant::now();
                enc.finish().context("finalizing video encoder")?;
                metrics::record("encode_finalize", start.elapsed());
            }
            Ok(())
        });

        Self {
            times: VecDeque::new(),
            layouts: CaptionLayout::new(time_base),
            viewer: Viewer::default().with_window_scale(0.5),
            tx: Some(tx),
            handle: Some(handle),
            frame_index: 0,
        }
    }

    // Both smoothing and face tracking delay frames but preserve order.
    // Keep the clock independent of image copies made by overlays and crops.
    pub fn queue_times(&mut self, times: Vec<Timing>) {
        self.times.extend(times);
    }

    /// Polls the preview window for a key press.
    pub fn wait_key(&mut self, delay_ms: u64) -> Option<Key> {
        self.viewer.wait_key(delay_ms)
    }

    /// True once the preview window has been opened and then closed by the user.
    pub fn is_window_exist_and_closed(&self) -> bool {
        self.viewer.is_window_exist_and_closed()
    }

    /// Displays (unless headless) and enqueues one output frame for encoding,
    /// consuming it.
    ///
    /// Takes the cropped image by value so the pixel buffer can be moved into the
    /// encode message (`into_rgb8`) rather than cloned. `imshow` stays on the
    /// calling (main) thread — required on macOS, where window operations must
    /// not run on a background thread — while only the plain RGB bytes cross to
    /// the encoder thread. Blocks if the encoder is more than the channel bound
    /// behind.
    pub fn write_frame(&mut self, img: Image, placement: Placement, headless: bool) -> Result<()> {
        if !headless {
            self.viewer.imshow(&img)?;
        }

        let rgb = img.into_rgb8();
        let (w, h) = (rgb.width() as usize, rgb.height() as usize);
        let data = rgb.into_raw();

        let timing = self
            .times
            .pop_front()
            .context("missing source frame timestamp")?;
        let sent = self
            .tx
            .as_ref()
            .expect("write_frame after finalize")
            .send(EncodeMsg { w, h, data, timing });
        if sent.is_err() {
            // The receiver was dropped, i.e. the encoder thread exited (almost
            // always with an error). Join it to surface the real cause rather
            // than a generic "terminated early" message.
            if let Some(handle) = self.handle.take() {
                match handle.join() {
                    Ok(Err(e)) => return Err(e.context("encoder thread failed")),
                    Err(_) => return Err(anyhow::anyhow!("encoder thread panicked")),
                    Ok(Ok(())) => {}
                }
            }
            return Err(anyhow::anyhow!("encoder thread terminated early"));
        }
        self.layouts.record(timing.pts, placement);
        self.frame_index += 1;
        Ok(())
    }

    pub fn take_caption_layout(&mut self) -> CaptionLayout {
        self.layouts.take()
    }

    /// Number of frames enqueued for encoding so far.
    pub fn frame_count(&self) -> usize {
        self.frame_index
    }

    /// Flushes and finalizes: drops the sender so the encoder thread drains its
    /// queue and writes the container trailer, then joins and propagates any
    /// encode error.
    pub fn finalize(&mut self) -> Result<()> {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("encoder thread panicked"))??;
        }
        anyhow::ensure!(self.times.is_empty(), "source frames were not rendered");
        Ok(())
    }
}

impl Drop for VideoSink {
    fn drop(&mut self) {
        // Ensure the mp4 is finalized (moov atom written, packets flushed) even
        // if the processing loop exits early via an error or panic before the
        // explicit finalize() runs. A successful finalize() already took the
        // sender and handle, so this is a no-op on the happy path. Errors can't
        // propagate out of drop, so they are logged.
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            match handle.join() {
                Ok(Err(err)) => {
                    eprintln!("warning: failed to finalize video output on drop: {err}")
                }
                Err(_) => eprintln!("warning: encoder thread panicked during drop"),
                Ok(Ok(())) => {}
            }
        }
    }
}

/// Snaps a dimension down to the nearest even number (minimum 2), as required by
/// H.264 yuv420p, which mandates even width and height.
pub fn make_even(dim: u32) -> u32 {
    (dim & !1).max(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_make_even() {
        assert_eq!(make_even(1080), 1080);
        assert_eq!(make_even(1081), 1080);
        assert_eq!(make_even(3), 2);
        assert_eq!(make_even(2), 2);
        assert_eq!(make_even(1), 2);
        assert_eq!(make_even(0), 2);
    }
}
