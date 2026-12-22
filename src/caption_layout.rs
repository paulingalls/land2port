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

    pub fn write_ass(&self, mut document: AssDocument, positioned: &Path) -> Result<()> {
        let (width, height) = (document.width, document.height);
        document.repair_timing();
        let AssDocument {
            mut output,
            format,
            cues,
            ..
        } = document;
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

pub struct AssDocument<'a> {
    width: u32,
    height: u32,
    output: String,
    format: EventFormat,
    pub cues: Vec<Cue<'a>>,
    caller_owned: bool,
}

impl<'a> AssDocument<'a> {
    pub fn parse(input: &'a str, caller_owned: bool) -> Result<Self> {
        let width = resolution(input, "PlayResX:", caller_owned)?;
        let height = resolution(input, "PlayResY:", caller_owned)?;
        let mut output = String::new();
        let mut in_events = false;
        let mut format = None;
        let mut cues = Vec::new();
        for (index, line) in input.lines().enumerate() {
            let number = index + 1;
            let parsed = if caller_owned {
                line.trim_start()
            } else {
                line
            };
            if parsed.starts_with('[') {
                ensure!(
                    !caller_owned || !in_events,
                    "line {number}: section after [Events]"
                );
                in_events = parsed.trim_end() == "[Events]";
            }
            if in_events && let Some(fields) = parsed.strip_prefix("Format:") {
                ensure!(
                    !caller_owned || format.is_none(),
                    "line {number}: repeated ASS event Format"
                );
                let parsed_format = EventFormat::parse(fields, caller_owned)
                    .with_context(|| format!("line {number}: invalid ASS event Format"))?;
                if caller_owned {
                    writeln!(output, "Format: {}", EVENT_FIELDS.join(", "))?;
                    format = Some(parsed_format);
                    continue;
                }
                format = Some(parsed_format);
            }
            if in_events && let Some(dialogue) = parsed.strip_prefix("Dialogue:") {
                let format = format
                    .as_ref()
                    .with_context(|| format!("line {number}: missing ASS event format"))?;
                cues.push(format.parse_event(dialogue, number)?);
            } else if !caller_owned || !in_events || !parsed.starts_with("Comment:") {
                writeln!(output, "{line}")?;
            }
        }
        ensure!(!caller_owned || in_events, "missing ASS [Events] section");
        ensure!(
            !caller_owned || !cues.is_empty(),
            "no readable Dialogue in ASS [Events]"
        );
        let format = format.context("missing ASS event format")?;
        Ok(Self {
            width,
            height,
            output,
            format,
            cues,
            caller_owned,
        })
    }

    pub fn font_probe(&self, styles: &[&str]) -> Result<String> {
        let mut output = self.output.clone();
        // Check fonts in omitted cues after the rendered sequence so they
        // cannot change libass's cached face selections for visible cues.
        let (visible, omitted): (Vec<_>, Vec<_>) =
            self.cues.iter().partition(|cue| cue.end > cue.start);
        for cue in visible.into_iter().chain(omitted) {
            self.format
                .write_event(&mut output, cue, (0, 100), cue.text())?;
        }
        for style in styles {
            writeln!(
                output,
                "Dialogue: 0,0:00:00.00,0:00:01.00,{style},,0,0,0,,Font"
            )?;
        }
        Ok(output)
    }

    fn repair_timing(&mut self) {
        let cues = &mut self.cues;
        if self.caller_owned {
            cues.retain(|cue| cue.end > cue.start);
            for index in 1..cues.len() {
                cues[index - 1].end = cues[index - 1].end.min(cues[index].start);
            }
            return;
        }
        // FFmpeg rounds a cue's start and duration separately, so adjoining cues can
        // overlap or part by a centisecond. libass keeps a cue raised by such an
        // overlap out of place until it ends.
        let cue_starts = cues.iter().map(|cue| cue.start).collect::<Vec<_>>();
        for cue in cues {
            if let Some(&next) = cue_starts
                .iter()
                .find(|&&next| next > cue.start && (next - cue.end).abs() <= 1)
            {
                cue.end = next;
            }
        }
    }
}

pub struct Cue<'a> {
    pub start: i128,
    pub end: i128,
    pub line: usize,
    fields: Vec<&'a str>,
}

impl Cue<'_> {
    pub fn text(&self) -> &str {
        self.fields[self.fields.len() - 1]
    }

    pub fn style(&self) -> &str {
        self.fields[3].trim()
    }

    pub fn effect(&self) -> &str {
        self.fields[8].trim()
    }
}

const EVENT_FIELDS: [&str; 10] = [
    "Layer", "Start", "End", "Style", "Name", "MarginL", "MarginR", "MarginV", "Effect", "Text",
];

struct EventFormat {
    count: usize,
    start: usize,
    end: usize,
    order: Vec<usize>,
}

impl EventFormat {
    fn parse(format: &str, caller_owned: bool) -> Result<Self> {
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
        if caller_owned {
            ensure!(
                fields.len() == EVENT_FIELDS.len(),
                "unsupported ASS event fields"
            );
            let order = EVENT_FIELDS
                .into_iter()
                .map(field)
                .collect::<Result<Vec<_>>>()?;
            Ok(Self {
                count: fields.len(),
                start: 1,
                end: 2,
                order,
            })
        } else {
            Ok(Self {
                count: fields.len(),
                start: field("Start")?,
                end: field("End")?,
                order: (0..fields.len()).collect(),
            })
        }
    }

    fn parse_event<'a>(&self, dialogue: &'a str, line: usize) -> Result<Cue<'a>> {
        let fields = dialogue.splitn(self.count, ',').collect::<Vec<_>>();
        ensure!(
            fields.len() == self.count,
            "line {line}: incomplete ASS dialogue"
        );
        let fields = self
            .order
            .iter()
            .map(|&index| fields[index])
            .collect::<Vec<_>>();
        let start = parse_time(fields[self.start])
            .with_context(|| format!("line {line}: invalid ASS start time"))?;
        let end = parse_time(fields[self.end])
            .with_context(|| format!("line {line}: invalid ASS end time"))?;
        Ok(Cue {
            start,
            end,
            line,
            fields,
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

fn resolution(input: &str, label: &str, caller_owned: bool) -> Result<u32> {
    let mut in_script_info = false;
    for (index, line) in input.lines().enumerate() {
        if line.trim_start().starts_with('[') {
            in_script_info = line.trim() == "[Script Info]";
        }
        if let Some(raw) = line.strip_prefix(label)
            && (!caller_owned || in_script_info)
        {
            let number = index + 1;
            let value = raw
                .trim()
                .parse::<u32>()
                .with_context(|| format!("line {number}: invalid ASS {label} {raw}"))?;
            ensure!(value > 0, "line {number}: invalid ASS {label} {value}");
            return Ok(value);
        }
    }
    anyhow::bail!("missing ASS {label}")
}

fn parse_time(time: &str) -> Result<i128> {
    let invalid = || format!("invalid ASS time {time}");
    let (clock, fraction) = time.trim().split_once('.').with_context(invalid)?;
    let parts = clock
        .split(':')
        .chain([fraction])
        .map(str::parse::<u32>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .with_context(invalid)?;
    let [hours, minutes, seconds, centiseconds] = parts[..] else {
        anyhow::bail!("{}", invalid());
    };
    ensure!(
        minutes < 60 && seconds < 60 && centiseconds < 100,
        "{}",
        invalid()
    );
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
