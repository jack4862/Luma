//! 字幕解码、cue 解析与分段。原文保留，分段保留 start/end 与来源。

use crate::error::{DomainError, DomainResult};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chunk {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

pub const CHUNK_MIN_MS: i64 = 8_000;
pub const CHUNK_MAX_MS: i64 = 20_000;
pub const CHUNK_MIN_CHARS: usize = 160;
pub const CHUNK_MAX_CHARS: usize = 400;

/// 检测 BOM / UTF-8 / UTF-16 / GB18030；解码失败即报错，不猜测。
pub fn decode_subtitle(bytes: &[u8]) -> DomainResult<String> {
    if bytes.is_empty() {
        return Err(DomainError::Invalid("empty subtitle".into()));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return std::str::from_utf8(&bytes[3..])
            .map(|s| s.to_string())
            .map_err(|_| DomainError::Invalid("utf8 with bom".into()));
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (text, _enc, had_errors) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        if had_errors {
            return Err(DomainError::Invalid("utf16le".into()));
        }
        return Ok(text.into_owned());
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (text, _enc, had_errors) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        if had_errors {
            return Err(DomainError::Invalid("utf16be".into()));
        }
        return Ok(text.into_owned());
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(text.to_string());
    }
    let (text, _enc, had_errors) = encoding_rs::GB18030.decode(bytes);
    if had_errors {
        return Err(DomainError::Invalid("gb18030".into()));
    }
    Ok(text.into_owned())
}

fn parse_timestamp(raw: &str) -> Option<i64> {
    let s = raw.trim();
    let (time_part, frac) = match s.find(['.', ',']) {
        Some(idx) => (&s[..idx], &s[idx + 1..]),
        None => (s, ""),
    };
    let parts: Vec<&str> = time_part.split(':').collect();
    let (h, m, sec) = match parts.len() {
        3 => (
            parts[0].parse::<i64>().ok()?,
            parts[1].parse::<i64>().ok()?,
            parts[2].parse::<i64>().ok()?,
        ),
        2 => (
            0,
            parts[0].parse::<i64>().ok()?,
            parts[1].parse::<i64>().ok()?,
        ),
        _ => return None,
    };
    let ms = if frac.is_empty() {
        0
    } else {
        let digits: String = frac.chars().filter(|c| c.is_ascii_digit()).collect();
        let value = digits.parse::<i64>().ok()?;
        match digits.len() {
            1 => value * 100,
            2 => value * 10,
            _ => value,
        }
    };
    Some(h * 3_600_000 + m * 60_000 + sec * 1_000 + ms)
}

/// 去掉 ASS 覆盖标签与 HTML 标签，换行转为空格。
pub fn strip_markup(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut depth_brace = 0usize;
    let mut depth_angle = 0usize;
    let mut escape = false;
    for c in line.chars() {
        if escape {
            escape = false;
            if depth_brace == 0 && depth_angle == 0 && (c == 'N' || c == 'n' || c == 'h') {
                out.push(' ');
            }
            continue;
        }
        match c {
            '\\' => escape = true,
            '{' => depth_brace += 1,
            '}' => depth_brace = depth_brace.saturating_sub(1),
            '<' => depth_angle += 1,
            '>' => depth_angle = depth_angle.saturating_sub(1),
            _ if depth_brace > 0 || depth_angle > 0 => {}
            _ => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_srt_or_vtt(text: &str) -> Vec<Cue> {
    let lines: Vec<&str> = text.lines().collect();
    let mut cues = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i].trim();
        if line.contains("-->") {
            let mut parts = line.split("-->");
            let start = parts.next().and_then(parse_timestamp);
            let end_raw = parts.next().unwrap_or("").trim();
            let end_token = end_raw.split_whitespace().next().unwrap_or("");
            let end = parse_timestamp(end_token);
            if let (Some(start_ms), Some(end_ms)) = (start, end) {
                let mut body = Vec::new();
                i += 1;
                while i < lines.len() {
                    let l = lines[i].trim();
                    if l.is_empty() || l.contains("-->") {
                        break;
                    }
                    body.push(l);
                    i += 1;
                }
                let cleaned = strip_markup(&body.join(" "));
                if !cleaned.is_empty() {
                    cues.push(Cue {
                        start_ms,
                        end_ms: end_ms.max(start_ms),
                        text: cleaned,
                    });
                }
                continue;
            }
        }
        i += 1;
    }
    cues
}

fn parse_ass(text: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("Dialogue:") {
            continue;
        }
        let rest = &trimmed["Dialogue:".len()..];
        let mut fields = rest.splitn(10, ',');
        let _layer = fields.next();
        let start = fields.next().and_then(parse_timestamp);
        let end = fields.next().and_then(parse_timestamp);
        // Style, Name, MarginL, MarginR, MarginV, Effect
        for _ in 0..6 {
            fields.next();
        }
        let body = fields.next().unwrap_or("");
        if let (Some(start_ms), Some(end_ms)) = (start, end) {
            let cleaned = strip_markup(body);
            if !cleaned.is_empty() {
                cues.push(Cue {
                    start_ms,
                    end_ms: end_ms.max(start_ms),
                    text: cleaned,
                });
            }
        }
    }
    cues
}

pub fn parse_cues(text: &str) -> Vec<Cue> {
    let head = text.trim_start();
    if head.contains("[Events]") && head.contains("Dialogue:") {
        return parse_ass(text);
    }
    parse_srt_or_vtt(text)
}

/// 合并 cue 为 8–20 s / 约 160–400 字的分段，保留首尾并设置 1 个 cue 的上下文重叠。
pub fn chunk_cues(cues: &[Cue]) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < cues.len() {
        let mut j = i;
        let mut chars = 0usize;
        let start = cues[i].start_ms;
        let mut end = cues[i].end_ms;
        while j < cues.len() {
            let next = &cues[j];
            let new_end = next.end_ms.max(end);
            let span = new_end - start;
            let new_chars = chars + next.text.chars().count();
            if j > i && (span > CHUNK_MAX_MS || new_chars > CHUNK_MAX_CHARS) {
                break;
            }
            end = new_end;
            chars = new_chars;
            j += 1;
            if span >= CHUNK_MIN_MS && chars >= CHUNK_MIN_CHARS {
                break;
            }
        }
        let text = cues[i..j]
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if !text.trim().is_empty() {
            out.push(Chunk {
                start_ms: start,
                end_ms: end,
                text,
            });
        }
        if j >= cues.len() {
            break;
        }
        i = if j - 1 > i { j - 1 } else { j };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt() {
        let srt = "1\n00:00:01,000 --> 00:00:04,000\n你好，世界\n\n2\n00:00:05,500 --> 00:00:08,000\n第二句\n";
        let cues = parse_cues(srt);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start_ms, 1000);
        assert_eq!(cues[0].end_ms, 4000);
        assert_eq!(cues[1].start_ms, 5500);
        assert_eq!(cues[1].text, "第二句");
    }

    #[test]
    fn parses_ass_and_strips_overrides() {
        let ass = "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:03.50,Default,,0,0,0,,{\\an8}你好\\N世界\n";
        let cues = parse_cues(ass);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start_ms, 1000);
        assert_eq!(cues[0].end_ms, 3500);
        assert_eq!(cues[0].text, "你好 世界");
    }

    #[test]
    fn parses_vtt() {
        let vtt = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nhello\n";
        let cues = parse_cues(vtt);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].end_ms, 2000);
    }

    #[test]
    fn decodes_boms_and_gb18030() {
        let utf8 = b"\xEF\xBB\xBFhello";
        assert_eq!(decode_subtitle(utf8).unwrap(), "hello");
        let mut le = vec![0xFF, 0xFE];
        le.extend_from_slice(&[0x60, 0x4F, 0x7D, 0x59]);
        assert_eq!(decode_subtitle(&le).unwrap(), "你好");
        let gb = encoding_rs::GB18030.encode("中文字幕").0;
        assert_eq!(decode_subtitle(&gb).unwrap(), "中文字幕");
        assert!(decode_subtitle(&[]).is_err());
    }

    #[test]
    fn chunks_keep_time_bounds_and_overlap() {
        let cues: Vec<Cue> = (0..12)
            .map(|i| Cue {
                start_ms: i * 3000,
                end_ms: i * 3000 + 2500,
                text: format!("句子{}", i),
            })
            .collect();
        let chunks = chunk_cues(&cues);
        assert!(chunks.len() >= 2);
        assert!(chunks[0].start_ms < chunks[1].start_ms);
        for c in &chunks {
            assert!(c.end_ms >= c.start_ms);
            assert!(c.end_ms - c.start_ms <= CHUNK_MAX_MS + 3000);
        }
    }

    #[test]
    fn chunking_terminates_on_long_single_cue() {
        let cues = vec![Cue {
            start_ms: 0,
            end_ms: 60_000,
            text: "长".repeat(1000),
        }];
        let chunks = chunk_cues(&cues);
        assert_eq!(chunks.len(), 1);
    }
}
