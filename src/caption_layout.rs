use anyhow::{Context, Result, ensure};
use std::fmt::Write;
use std::fs;
use std::path::Path;
use video_rs::ffmpeg::Rational;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Bottom,
    Split { seam: u32, height: u32 },
}

pub struct CaptionLayout {
    time_base: Rational,
    starts: Vec<(i64, Placement)>,
}

impl CaptionLayout {
    pub fn new(time_base: Rational) -> Self {
        Self {
            time_base,
            starts: Vec::new(),
        }
    }

    pub fn take(&mut self) -> Self {
        Self {
            time_base: self.time_base,
            starts: std::mem::take(&mut self.starts),
        }
    }

    pub fn record(&mut self, pts: i64, placement: Placement) {
        if self
            .starts
            .last()
            .is_none_or(|&(_, previous)| previous != placement)
        {
            self.starts.push((pts, placement));
        }
    }

    pub fn write_ass(&self, converted: &Path, positioned: &Path) -> Result<()> {
        let input = fs::read_to_string(converted).context("reading converted ASS captions")?;
        let width = resolution(&input, "PlayResX:")?;
        let height = resolution(&input, "PlayResY:")?;
        let mut starts = self
            .starts
            .iter()
            .map(|&(pts, placement)| {
                // The subtitles filter can truncate a floating-point frame time to
                // the millisecond below an exact centisecond.
                let millis = i128::from(pts) * i128::from(self.time_base.0) * 1000;
                let denominator = i128::from(self.time_base.1);
                let time = ((millis - denominator).div_euclid(10 * denominator)).max(0);
                (time, placement)
            })
            .collect::<Vec<_>>();
        starts.first_mut().context("no rendered caption layouts")?.0 = 0;

        let mut output = String::new();
        let mut in_events = false;
        let mut format = None;
        for line in input.lines() {
            if line.starts_with('[') {
                in_events = line == "[Events]";
            }
            if in_events && let Some(fields) = line.strip_prefix("Format:") {
                format = Some(EventFormat::parse(fields)?);
            }
            if in_events && let Some(dialogue) = line.strip_prefix("Dialogue:") {
                let format = format.as_ref().context("missing ASS event format")?;
                let fields = dialogue.splitn(format.count, ',').collect::<Vec<_>>();
                ensure!(fields.len() == format.count, "incomplete ASS dialogue");
                let cue_start = parse_time(fields[format.start])?;
                let cue_end = parse_time(fields[format.end])?;
                let first = starts.partition_point(|&(time, _)| time <= cue_start) - 1;
                for (index, &(time, placement)) in starts.iter().enumerate().skip(first) {
                    if time >= cue_end {
                        break;
                    }
                    let start = time.max(cue_start);
                    let end = starts
                        .get(index + 1)
                        .map_or(cue_end, |&(next, _)| next.min(cue_end));
                    if start < end {
                        format.write_piece(
                            &mut output,
                            &fields,
                            start,
                            end,
                            placement,
                            (width, height),
                        )?;
                    }
                }
            } else {
                writeln!(output, "{line}")?;
            }
        }
        fs::write(positioned, output).context("writing positioned ASS captions")
    }
}

struct EventFormat {
    count: usize,
    start: usize,
    end: usize,
}

impl EventFormat {
    fn parse(format: &str) -> Result<Self> {
        let fields = format.split(',').map(str::trim).collect::<Vec<_>>();
        ensure!(
            fields.last() == Some(&"Text"),
            "ASS Text must be the final event field"
        );
        let field = |name| {
            fields
                .iter()
                .position(|&field| field == name)
                .with_context(|| format!("missing ASS {name} event field"))
        };
        Ok(Self {
            count: fields.len(),
            start: field("Start")?,
            end: field("End")?,
        })
    }

    fn write_piece(
        &self,
        output: &mut String,
        fields: &[&str],
        start: i128,
        end: i128,
        placement: Placement,
        resolution: (u32, u32),
    ) -> Result<()> {
        output.push_str("Dialogue:");
        for (index, field) in fields.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            if index == self.start {
                write_time(output, start)?;
            } else if index == self.end {
                write_time(output, end)?;
            } else {
                if index == self.count - 1
                    && let Placement::Split { seam, height } = placement
                {
                    let x = f64::from(resolution.0) / 2.0;
                    let y = f64::from(seam) * f64::from(resolution.1) / f64::from(height);
                    write!(output, r"{{\an5\pos({x},{y})}}")?;
                }
                output.push_str(field);
            }
        }
        writeln!(output)?;
        Ok(())
    }
}

fn resolution(input: &str, label: &str) -> Result<u32> {
    let value = input
        .lines()
        .find_map(|line| line.strip_prefix(label))
        .with_context(|| format!("missing ASS {label}"))?
        .trim()
        .parse()?;
    ensure!(value > 0, "invalid ASS {label} {value}");
    Ok(value)
}

fn parse_time(time: &str) -> Result<i128> {
    let parts = time
        .trim()
        .split([':', '.'])
        .map(str::parse::<u32>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .with_context(|| format!("invalid ASS time {time}"))?;
    let [hours, minutes, seconds, centiseconds] = parts[..] else {
        anyhow::bail!("invalid ASS time {time}");
    };
    Ok(
        ((i128::from(hours) * 60 + i128::from(minutes)) * 60 + i128::from(seconds)) * 100
            + i128::from(centiseconds),
    )
}

fn write_time(output: &mut String, time: i128) -> std::fmt::Result {
    write!(
        output,
        "{}:{:02}:{:02}.{:02}",
        time / 360_000,
        time / 6000 % 60,
        time / 100 % 60,
        time % 100
    )
}
