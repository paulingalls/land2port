use crate::caption_layout::AssDocument;
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashSet;
use std::fs;
use std::process::Command;
use ttf_parser::{Face, name_id};

pub fn validate(bytes: &[u8]) -> Result<AssDocument<'_>> {
    let input = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .context("ASS captions must use UTF-8")?;
    let mut document = AssDocument::parse(input, true)?;
    let styles = style_names(input)?;
    let has_style = |name: &str| styles.contains(&name);
    for cue in &document.cues {
        let line = cue.line;
        let style = cue.style();
        ensure!(
            has_style(style),
            "line {line}: undefined ASS style {style:?}"
        );
        ensure!(
            cue.effect().is_empty(),
            "line {line}: non-empty ASS Effect field"
        );
        for tag in tags(cue.text()) {
            if let Some(reset) = tag.strip_prefix('r') {
                let reset = reset.trim();
                ensure!(
                    reset.is_empty() || has_style(reset),
                    "line {line}: undefined ASS style {reset:?}"
                );
            }
            if let Some(tag) = forbidden(tag) {
                bail!("line {line}: unsupported ASS override tag \\{tag}");
            }
        }
    }

    document.cues.sort_by_key(|cue| (cue.start, cue.end));
    let mut latest_end = 0;
    for cue in document.cues.iter().filter(|cue| cue.end > cue.start) {
        ensure!(
            latest_end <= cue.start + 1,
            "line {}: ASS events overlap by more than one centisecond",
            cue.line
        );
        latest_end = latest_end.max(cue.end);
    }
    verify_fonts(&document.font_probe(&styles)?)?;
    Ok(document)
}

fn style_names(input: &str) -> Result<Vec<&str>> {
    let mut in_styles = false;
    let mut format = None;
    let mut styles = Vec::new();
    for (index, line) in input.lines().enumerate() {
        let line = line.trim();
        let number = index + 1;
        if line.starts_with('[') {
            in_styles = line == "[V4+ Styles]";
        }
        if !in_styles {
            continue;
        }
        if let Some(fields) = line.strip_prefix("Format:") {
            let fields = fields.split(',').map(str::trim).collect::<Vec<_>>();
            let name = fields
                .iter()
                .position(|&field| field == "Name")
                .with_context(|| format!("line {number}: missing ASS style Name field"))?;
            ensure!(
                fields.contains(&"Fontname"),
                "line {number}: missing ASS Fontname field"
            );
            format = Some((name, fields.len()));
        }
        if let Some(style) = line.strip_prefix("Style:") {
            let (name, count) =
                format.with_context(|| format!("line {number}: missing ASS style Format"))?;
            let fields = style.split(',').collect::<Vec<_>>();
            ensure!(fields.len() == count, "line {number}: incomplete ASS Style");
            let name = fields[name].trim();
            ensure!(!name.is_empty(), "line {number}: empty ASS style name");
            styles.push(name);
        }
    }
    Ok(styles)
}

fn tags(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let (_, block) = text.split_once('{')?;
        let (content, rest) = block.split_once('}')?;
        text = rest;
        Some(content.split('\\').skip(1).map(str::trim_start))
    })
    .flatten()
}

fn forbidden(tag: &str) -> Option<&'static str> {
    // libass matches command prefixes, including longer commands before `a` and `p`.
    if tag.starts_with("alpha") || tag.starts_with("pbo") {
        return None;
    }
    [
        "pos", "move", "an", "a", "org", "clip", "iclip", "p", "t", "fade", "fad", "kf", "ko", "k",
        "K",
    ]
    .into_iter()
    .find(|name| tag.starts_with(name))
}

fn verify_fonts(probe: &str) -> Result<()> {
    let directory = tempfile::tempdir().context("creating ASS font probe directory")?;
    fs::write(directory.path().join("probe.ass"), probe).context("writing ASS font probe")?;
    let result = Command::new("ffmpeg")
        .current_dir(directory.path())
        .args([
            "-hide_banner",
            "-v",
            "verbose",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=s=64x64",
            "-vf",
            "subtitles=probe.ass",
            "-frames:v",
            "1",
            "-f",
            "null",
            "-",
        ])
        .output()
        .context("running ffmpeg ASS font probe")?;
    let log = String::from_utf8(result.stderr).context("reading ffmpeg ASS font diagnostics")?;
    ensure!(
        result.status.success(),
        "ffmpeg ASS font probe failed: {}",
        log.trim()
    );
    let mut selected = HashSet::new();
    for record in log
        .lines()
        .filter_map(|line| line.split_once("fontselect: ").map(|(_, record)| record))
    {
        if record.starts_with("failed to find any fallback with glyph ") {
            continue;
        }
        let (key, requested, file, postscript) = parse_selection(record)
            .with_context(|| format!("unrecognized ffmpeg fontselect record: {record}"))?;
        // Later selections for the same request are per-glyph fallbacks.
        if selected.insert(key) {
            let family = requested.strip_prefix('@').unwrap_or(requested);
            let matched = selected_face_matches(file, postscript, family)
                .with_context(|| format!("checking ASS font {requested:?}"))?;
            ensure!(
                matched,
                "ASS font {requested:?} is not installed or resolved to {postscript:?}"
            );
        }
    }
    ensure!(
        !selected.is_empty(),
        "ffmpeg ASS font probe produced no fontselect records"
    );
    Ok(())
}

fn parse_selection(record: &str) -> Option<(&str, &str, &str, &str)> {
    let (key, selected) = record.strip_prefix('(')?.split_once(") -> ")?;
    let mut request = key.rsplitn(3, ", ");
    request.next()?.parse::<i32>().ok()?;
    request.next()?.parse::<i32>().ok()?;
    let requested = request.next()?;
    let mut face = selected.rsplitn(3, ", ");
    let postscript = face.next()?;
    face.next()?.parse::<i32>().ok()?;
    let file = face.next()?;
    Some((key, requested, file, postscript))
}

fn selected_face_matches(file: &str, postscript: &str, family: &str) -> Result<bool> {
    let data = fs::read(file).with_context(|| format!("reading selected font file {file:?}"))?;
    let matches = (0..ttf_parser::fonts_in_collection(&data).unwrap_or(1))
        .filter_map(|index| Face::parse(&data, index).ok())
        .find(|face| {
            face.names().into_iter().any(|name| {
                name.name_id == name_id::POST_SCRIPT_NAME
                    && font_name(name).as_deref() == Some(postscript)
            })
        })
        .with_context(|| format!("could not read selected face {postscript:?} in {file:?}"))?;
    let family = family.to_lowercase();
    Ok(matches.names().into_iter().any(|name| {
        matches!(
            name.name_id,
            name_id::FAMILY
                | name_id::FULL_NAME
                | name_id::POST_SCRIPT_NAME
                | name_id::TYPOGRAPHIC_FAMILY
        ) && font_name(name).is_some_and(|name| name.to_lowercase() == family)
    }))
}

fn font_name(name: ttf_parser::name::Name<'_>) -> Option<String> {
    if name.platform_id == ttf_parser::PlatformId::Macintosh && name.encoding_id == 0 {
        let mac_roman = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
        let high = mac_roman.chars().collect::<Vec<_>>();
        return Some(
            name.name
                .iter()
                .map(|&byte| match byte {
                    0..=127 => char::from(byte),
                    _ => high[usize::from(byte) - 128],
                })
                .collect(),
        );
    }
    name.to_string()
}
