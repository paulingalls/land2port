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
        let AssDocument { width, height, mut output, format, mut cues } =
            AssDocument::parse(&input)?;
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

        // FFmpeg rounds a cue's start and duration separately, so adjoining cues can
        // overlap or part by a centisecond. libass keeps a cue raised by such an
        // overlap out of place until it ends.
        let cue_starts = cues.iter().map(|cue| cue.start).collect::<Vec<_>>();
        for cue in &mut cues {
            if let Some(&next) = cue_starts
                .iter()
                .find(|&&next| next > cue.start && (next - cue.end).abs() <= 1)
            {
                cue.end = next;
            }
        }
        for (index, &(start, placement)) in starts.iter().enumerate() {
            let end = starts.get(index + 1).map_or(i128::MAX, |next| next.0);
            let shown = cues
                .iter()
                .filter(|cue| cue.start.max(start) < cue.end.min(end))
                .collect::<Vec<_>>();
            match placement {
                Placement::Bottom => {
                    for cue in shown {
                        let span = (cue.start.max(start), cue.end.min(end));
                        format.write_event(&mut output, cue, span, cue.text())?;
                    }
                }
                Placement::Split { seam, height: rows } => {
                    let x = f64::from(width) / 2.0;
                    let y = f64::from(seam) * f64::from(height) / f64::from(rows);
                    let mut edges = shown
                        .iter()
                        .flat_map(|cue| [cue.start.max(start), cue.end.min(end)])
                        .collect::<Vec<_>>();
                    edges.sort_unstable();
                    edges.dedup();
                    for span in edges.windows(2) {
                        // libass overprints events that share a \pos, so overlapping cues
                        // become one event. Later cues go on top, as libass stacks them at
                        // the bottom, and \r keeps one cue's inline style out of the next.
                        let active = shown
                            .iter()
                            .rev()
                            .filter(|cue| cue.start <= span[0] && span[1] <= cue.end)
                            .collect::<Vec<_>>();
                        let Some(cue) = active.last() else { continue };
                        let text = active.iter().map(|cue| cue.text()).collect::<Vec<_>>();
                        let text = format!(r"{{\an5\pos({x},{y})}}{}", text.join(r"\N{\r}"));
                        format.write_event(&mut output, cue, (span[0], span[1]), &text)?;
                    }
                }
            }
        }
        fs::write(positioned, output).context("writing positioned ASS captions")
    }
}

struct AssDocument<'a> {
    width: u32,
    height: u32,
    output: String,
    format: EventFormat,
    cues: Vec<Cue<'a>>,
}

impl<'a> AssDocument<'a> {
    fn parse(input: &'a str) -> Result<Self> {
        let width = resolution(input, "PlayResX:")?;
        let height = resolution(input, "PlayResY:")?;
        let mut output = String::new();
        let mut in_events = false;
        let mut format = None;
        let mut cues = Vec::new();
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
                cues.push(Cue {
                    start: parse_time(fields[format.start])?,
                    end: parse_time(fields[format.end])?,
                    fields,
                });
            } else {
                writeln!(output, "{line}")?;
            }
        }
        let format = format.context("missing ASS event format")?;
        Ok(Self { width, height, output, format, cues })
    }
}

struct Cue<'a> {
    start: i128,
    end: i128,
    fields: Vec<&'a str>,
}

impl Cue<'_> {
    fn text(&self) -> &str {
        self.fields[self.fields.len() - 1]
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

    fn write_event(
        &self,
        output: &mut String,
        cue: &Cue,
        (start, end): (i128, i128),
        text: &str,
    ) -> Result<()> {
        output.push_str("Dialogue:");
        for (index, field) in cue.fields[..self.count - 1].iter().enumerate() {
            if index == self.start {
                write_time(output, start)?;
            } else if index == self.end {
                write_time(output, end)?;
            } else {
                output.push_str(field);
            }
            output.push(',');
        }
        writeln!(output, "{text}")?;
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
