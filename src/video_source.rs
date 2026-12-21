use anyhow::{Context, Result, ensure};
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use usls::{DataLoader, Image, SourceType};
use video_rs::ffmpeg::{
    self, Packet, Rational, Rescale, codec, format, frame, media, software::scaling,
};

/// Presentation times and durations in integer ticks of the source stream.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub pts: i64,
    pub duration: i64,
}

struct Timeline {
    origin: Option<i64>,
    previous: Option<Timing>,
    frame_period: Rational,
    time_base: Rational,
    index: i64,
}

impl Timeline {
    fn new(rate: Rational, time_base: Rational) -> Self {
        Self {
            origin: None,
            previous: None,
            frame_period: rate.invert(),
            time_base,
            index: 0,
        }
    }

    fn next(&mut self, timestamp: Option<i64>, duration: i64) -> Timing {
        let expected = self.previous.map_or(0, |last| last.pts + last.duration);
        let pts = timestamp
            .map(|t| t - *self.origin.get_or_insert_with(|| t - expected))
            .filter(|&pts| self.previous.is_none_or(|last| pts > last.pts))
            .unwrap_or(expected);
        let duration = if duration > 0 {
            duration
        } else {
            // Round absolute times, so a fractional frame period does not
            // accumulate a rounding error on streams without timestamps.
            let tick = |i: i64| i.rescale(self.frame_period, self.time_base);
            (tick(self.index + 1) - tick(self.index)).max(1)
        };
        self.index += 1;
        let timing = Timing { pts, duration };
        self.previous = Some(timing);
        timing
    }
}

#[derive(Default)]
pub struct Batch {
    pub origin: Option<i64>,
    pub images: Vec<Image>,
    pub times: Vec<Timing>,
}

pub struct VideoSource {
    pub rate: Rational,
    pub time_base: Rational,
    batches: Receiver<Result<Option<Batch>>>,
}

impl VideoSource {
    pub fn open(source: &str, batch_size: usize) -> Result<Self> {
        let (tx, batches) = sync_channel(2);
        let source_type = source.parse::<SourceType>();
        if matches!(
            source_type,
            Ok(SourceType::Image(_)
                | SourceType::ImageUrl(_)
                | SourceType::Directory(_)
                | SourceType::Webcam(_))
        ) {
            let loader = DataLoader::new(source)?.with_batch(batch_size).stream()?;
            std::thread::spawn(move || {
                let mut pts = 0;
                for images in loader {
                    let times = (pts..pts + images.len() as i64)
                        .map(|pts| Timing { pts, duration: 1 })
                        .collect();
                    pts += images.len() as i64;
                    if tx
                        .send(Ok(Some(Batch {
                            images,
                            times,
                            origin: None,
                        })))
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = tx.send(Ok(None));
            });
            return Ok(Self {
                rate: Rational(30, 1),
                time_base: Rational(1, 30),
                batches,
            });
        }

        // Read presentation metadata on the decoded frame. The high-level
        // loader exposes packet DTS, which can be absent or reordered.
        ffmpeg::init()?;
        let mut input = format::input(&Path::new(source)).context("opening video source")?;
        let stream = input
            .streams()
            .best(media::Type::Video)
            .context("no video stream")?;
        let index = stream.index();
        let time_base = stream.time_base();
        ensure!(
            time_base.0 > 0 && time_base.1 > 0,
            "invalid video time base"
        );
        let rate = [stream.avg_frame_rate(), stream.rate()]
            .into_iter()
            .find(|r| r.0 > 0 && r.1 > 0)
            .unwrap_or(Rational(30, 1));
        let mut decoder = codec::Context::from_parameters(stream.parameters())?.decoder();
        decoder.set_packet_time_base(time_base);
        let mut decoder = decoder.video()?;
        let mut timeline = Timeline::new(rate, time_base);
        std::thread::spawn(move || {
            let result = decode(
                &mut input,
                index,
                &mut decoder,
                &mut timeline,
                batch_size,
                &tx,
            );
            let _ = tx.send(result.map(|_| None));
        });
        Ok(Self {
            rate,
            time_base,
            batches,
        })
    }

    pub fn next_batch(&self) -> Result<Option<Batch>> {
        self.batches
            .recv()
            .context("video decoder stopped unexpectedly")?
    }
}

fn decode(
    input: &mut format::context::Input,
    index: usize,
    decoder: &mut ffmpeg::decoder::Video,
    timeline: &mut Timeline,
    batch_size: usize,
    tx: &SyncSender<Result<Option<Batch>>>,
) -> Result<()> {
    let (w, h) = (decoder.width(), decoder.height());
    let mut scaler = scaling::Context::get(
        decoder.format(),
        w,
        h,
        format::Pixel::RGB24,
        w,
        h,
        scaling::Flags::AREA,
    )?;
    let mut batch = Batch::default();
    let mut rgb = frame::Video::empty();
    let mut decoded = frame::Video::empty();
    let mut flushing = false;
    loop {
        match decoder.receive_frame(&mut decoded) {
            Ok(()) => {
                let timing = timeline.next(
                    decoded.timestamp().or_else(|| decoded.pts()),
                    decoded.packet().duration,
                );
                scaler.run(&decoded, &mut rgb)?;
                let mut image = image::RgbImage::new(w, h);
                let row_bytes = w as usize * 3;
                for (dst, src) in image
                    .as_mut()
                    .chunks_exact_mut(row_bytes)
                    .zip(rgb.data(0).chunks_exact(rgb.stride(0)))
                {
                    dst.copy_from_slice(&src[..row_bytes]);
                }
                batch.origin = timeline.origin;
                batch.images.push(image.into());
                batch.times.push(timing);
                if batch.images.len() == batch_size
                    && tx.send(Ok(Some(std::mem::take(&mut batch)))).is_err()
                {
                    return Ok(());
                }
            }
            Err(ffmpeg::Error::Other {
                errno: ffmpeg::error::EAGAIN,
            }) if !flushing => {
                if !feed_packet(
                    index,
                    |packet| packet.read(input),
                    |packet| decoder.send_packet(packet),
                )? {
                    decoder.send_eof()?;
                    flushing = true;
                }
            }
            Err(ffmpeg::Error::Eof) if flushing => break,
            Err(error) => return Err(error.into()),
        }
    }
    if !batch.images.is_empty() {
        let _ = tx.send(Ok(Some(batch)));
    }
    Ok(())
}

// Returns false only at demuxer EOF, when the decoder needs flushing.
fn feed_packet(
    index: usize,
    mut read: impl FnMut(&mut Packet) -> Result<(), ffmpeg::Error>,
    mut send: impl FnMut(&Packet) -> Result<(), ffmpeg::Error>,
) -> Result<bool, ffmpeg::Error> {
    loop {
        let mut packet = Packet::empty();
        let result = match read(&mut packet) {
            Ok(()) if packet.stream() == index => send(&packet),
            Ok(()) => continue,
            Err(ffmpeg::Error::Eof) => return Ok(false),
            Err(error) => Err(error),
        };
        // A bad packet can be skipped. Retrying a latched I/O error can spin forever.
        match result {
            Err(ffmpeg::Error::InvalidData) => eprintln!("Skipping corrupt packet"),
            other => return other.map(|()| true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_corruption_skips_to_the_next_video_packet_without_masking_io_errors() {
        use ffmpeg::Error::{Eof, Exit, InvalidData};
        let mut packets = [Err(InvalidData), Ok(1), Ok(0), Ok(0), Err(Eof), Err(Exit)].into_iter();
        let mut read = |packet: &mut Packet| {
            packet.set_stream(packets.next().unwrap()?);
            Ok(())
        };
        let mut sends = [Err(InvalidData), Ok(())].into_iter();
        let mut send = |packet: &Packet| {
            assert_eq!(packet.stream(), 0);
            sends.next().unwrap()
        };
        assert_eq!(feed_packet(0, &mut read, &mut send), Ok(true));
        assert_eq!(feed_packet(0, &mut read, &mut send), Ok(false));
        assert_eq!(feed_packet(0, read, send), Err(Exit));
    }

    #[test]
    fn missing_times_do_not_accumulate_rounding_error() {
        let mut timeline = Timeline::new(Rational(30000, 1001), Rational(1, 1000));
        for _ in 0..30000 {
            timeline.next(None, 0);
        }
        // 30,000 frames at 30000/1001 fps in a millisecond time base.
        assert_eq!(timeline.next(None, 0).pts, 1_001_000);
    }

    #[test]
    fn invalid_times_recover_at_the_next_valid_source_time() {
        let mut timeline = Timeline::new(Rational(25, 1), Rational(1, 1000));
        assert_eq!(timeline.next(Some(-100), 60).pts, 0);
        assert_eq!(timeline.next(None, 0).pts, 60);
        assert_eq!(timeline.next(Some(5), 0).pts, 105);
        assert_eq!(timeline.next(Some(5), 0).pts, 145);
        assert_eq!(timeline.next(Some(0), 0).pts, 185);
        assert_eq!(timeline.next(Some(400), 0).pts, 500);
    }
}
