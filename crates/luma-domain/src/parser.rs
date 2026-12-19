//! 文件名解析：每一步都记录证据，不使用不可解释的“魔法正则”。
//!
//! 顺序：去扩展名 → 提取季/集标记 → 去技术标签 → 提取年份 → 清洗标题。
//! 解析器版本写入结果，升级后允许重跑，但不自动覆盖人工绑定。

use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

pub const PARSER_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedName {
    pub title: String,
    pub normalized_title: String,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub episode_end: Option<i32>,
    pub is_series: bool,
    pub confidence_x1000: i32,
    pub evidence: Vec<String>,
    pub parser_version: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok {
    Other,
    HardTag,
    SoftTag,
    Year,
    Number,
}

impl Tok {
    fn is_marker(self) -> bool {
        matches!(self, Tok::HardTag | Tok::Year)
    }
}

#[derive(Debug, Clone)]
struct Token {
    text: String,
    class: Tok,
    start: usize,
    end: usize,
}

#[derive(Debug, Clone)]
struct EpisodeMarker {
    season: Option<i32>,
    episode: i32,
    episode_end: Option<i32>,
    span: (usize, usize),
    evidence: String,
}

static RE_SE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z0-9])s(\d{1,3})[._\s-]*e(\d{1,4})(?:[._\s-]*-[._\s-]*e?(\d{1,4}))?")
        .unwrap()
});
static RE_SEASON_EP_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z])season[._\s-]*(\d{1,3})[._\s-]*(?:episode|ep)[._\s-]*(\d{1,4})")
        .unwrap()
});
static RE_CN_SE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"第\s*(\d{1,3})\s*季[._\s-]*第\s*(\d{1,4})\s*集").unwrap());
static RE_X: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^|[^0-9a-z])(\d{1,2})x(\d{1,3})").unwrap());
static RE_EP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])ep[._\s-]*(\d{1,4})").unwrap());
static RE_CN_EP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"第\s*(\d{1,4})\s*集").unwrap());
static RE_E: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-z0-9])e(\d{1,4})").unwrap());

static RE_SEASON_DIR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[^a-z0-9])season[._\s-]*(\d{1,3})|(?:^|[^a-z0-9])s(\d{1,3})(?:[^0-9]|$)|第\s*(\d{1,3})\s*季",
    )
    .unwrap()
});

static RE_HARD_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:\d{3,4}[pi]|4k|8k|uhd|fhd|qhd|2k|x26[45]|h26[45]|hevc|avc|av1|vp9|xvid|divx|mpeg2|10bit|8bit|hi10p|hdr|hdr10|hdr10\+|hdr10plus|dv|dovi|dolbyvision|hlg|sdr|aac|ac3|eac3|ddp?\d|dd\d|dts|dts\d|dtshd|dtsx|truehd|truehd\d|atmos|atmos\d|flac|mp3|opus|pcm|lpcm|\dch|bluray|bdrip|brrip|bdremux|remux|webdl|webrip|hdrip|hdtv|dvdscr|cdrip|vhsrip|中字|中英|双语|国语|粤语|内封|外挂|简繁|繁体|简体|未删减|加长版|导演剪辑版|修复版|重制版|完整版|高清|超清|蓝光)$",
    )
    .unwrap()
});

const SOFT_TAGS: &[&str] = &[
    "web",
    "ts",
    "tc",
    "cam",
    "hc",
    "scr",
    "dd",
    "multi",
    "dual",
    "sub",
    "subs",
    "subbed",
    "dubbed",
    "extended",
    "uncut",
    "remastered",
    "remaster",
    "imax",
    "limited",
    "proper",
    "repack",
    "internal",
    "dvd",
    "workprint",
    "screener",
    "hdts",
    "r5",
    "korean",
    "chinese",
    "english",
    "japanese",
    "french",
    "german",
    "spanish",
    "russian",
    "italian",
    "hindi",
    "thai",
    "mandarin",
    "cantonese",
];

const RESOLUTION_NUMBERS: &[i32] = &[480, 576, 720, 1080, 1440, 2160, 4320];

const MEDIA_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "mts",
    "vob", "rm", "rmvb", "3gp", "ogv", "asf", "divx", "f4v", "mpe", "m2v",
];

/// 是否为受支持的媒体扩展名（扫描器与解析器共用）。
pub fn is_media_extension(ext: &str) -> bool {
    MEDIA_EXTENSIONS.contains(&ext.to_lowercase().as_str())
}

fn is_separator(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t'
            | '\u{3000}'
            | '_'
            | '-'
            | '['
            | ']'
            | '('
            | ')'
            | '{'
            | '}'
            | '+'
            | '~'
            | ','
            | '|'
            | '@'
            | '#'
            | '='
            | '&'
            | '!'
            | '?'
            | ';'
            | ':'
            | '.'
    )
}

fn strip_extension(name: &str) -> &str {
    let lower = name.to_lowercase();
    if let Some(dot) = lower.rfind('.') {
        let ext = &lower[dot + 1..];
        if MEDIA_EXTENSIONS.contains(&ext) {
            return &name[..dot];
        }
    }
    name
}

fn replace_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    let lower_h = haystack.to_lowercase();
    let lower_n = needle.to_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut idx = 0usize;
    while let Some(pos) = lower_h[idx..].find(&lower_n) {
        let abs = idx + pos;
        out.push_str(&haystack[idx..abs]);
        out.push_str(replacement);
        idx = abs + lower_n.len();
    }
    out.push_str(&haystack[idx..]);
    out
}

fn pre_normalize(s: &str) -> String {
    let mut out = s.to_string();
    for (from, to) in [
        ("web-dl", "webdl"),
        ("web.dl", "webdl"),
        ("dts-hd", "dtshd"),
        ("dts-x", "dtsx"),
        ("blu-ray", "bluray"),
        ("dolby-vision", "dolbyvision"),
        ("dolby.vision", "dolbyvision"),
        ("h-264", "h264"),
        ("h.264", "h264"),
        ("h-265", "h265"),
        ("h.265", "h265"),
        ("x-264", "x264"),
        ("x-265", "x265"),
        ("dd+", "ddp"),
    ] {
        out = replace_ci(&out, from, to);
    }
    out
}

fn classify(text: &str) -> Tok {
    if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()) {
        if text.len() == 4 {
            if let Ok(v) = text.parse::<i32>() {
                if (1900..=2099).contains(&v) {
                    return Tok::Year;
                }
            }
        }
        if let Ok(v) = text.parse::<i32>() {
            if RESOLUTION_NUMBERS.contains(&v) {
                return Tok::HardTag;
            }
        }
        return Tok::Number;
    }
    let lower = text.to_lowercase();
    if RE_HARD_TAG.is_match(&lower) {
        return Tok::HardTag;
    }
    if SOFT_TAGS.contains(&lower.as_str()) {
        return Tok::SoftTag;
    }
    Tok::Other
}

fn tokenize(s: &str) -> Vec<Token> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut cur_start = 0usize;
    let mut cur_end = 0usize;
    for &(byte_idx, c) in &chars {
        if is_separator(c) {
            if !cur.is_empty() {
                let class = classify(&cur);
                tokens.push(Token {
                    text: std::mem::take(&mut cur),
                    class,
                    start: cur_start,
                    end: cur_end,
                });
            }
        } else {
            if cur.is_empty() {
                cur_start = byte_idx;
            }
            cur.push(c);
            cur_end = byte_idx + c.len_utf8();
        }
    }
    if !cur.is_empty() {
        let class = classify(&cur);
        tokens.push(Token {
            text: cur,
            class,
            start: cur_start,
            end: cur_end,
        });
    }
    tokens
}

fn next_char(s: &str, end: usize) -> Option<char> {
    s[end..].chars().next()
}

/// 数字组结束后的边界：数字后不能再接数字；字母后只能是 `E/e/x/X + 数字`（双集续写）。
/// 发布组里出现的 `S01E05GRP` 因此会被拒绝。
fn boundary_ok(s: &str, end: usize) -> bool {
    match next_char(s, end) {
        None => true,
        Some(c) if c.is_ascii_digit() => false,
        Some(c) if c.is_alphabetic() => {
            let rest = &s[end..];
            let next = rest[c.len_utf8()..].chars().next();
            matches!(c, 'e' | 'E' | 'x' | 'X') && next.map(|d| d.is_ascii_digit()).unwrap_or(false)
        }
        Some(_) => true,
    }
}

/// 紧跟在集号后的 `E06` / `x06` 形式双集。
fn continuation_episode(s: &str, end: usize) -> Option<i32> {
    let rest = &s[end..];
    let mut chars = rest.chars();
    let first = chars.next()?;
    if !matches!(first, 'e' | 'E' | 'x' | 'X') {
        return None;
    }
    let digits: String = chars.take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 4 {
        return None;
    }
    digits.parse::<i32>().ok()
}

fn valid_episode_end(episode: i32, end_ep: Option<i32>) -> Option<i32> {
    let end_ep = end_ep?;
    if end_ep <= episode
        || end_ep > 9999
        || RESOLUTION_NUMBERS.contains(&end_ep)
        || (1900..=2099).contains(&end_ep)
    {
        return None;
    }
    Some(end_ep)
}

fn find_episode_marker(s: &str) -> Option<EpisodeMarker> {
    // 1) S01E05 / S01.E05 / S01-E05 / S01E05-E06 / S01E05E06
    for c in RE_SE.captures_iter(s) {
        let whole = c.get(0).unwrap();
        let ep_match = c.get(2);
        let Some(ep_m) = ep_match else { continue };
        let check_end = c.get(3).map(|m| m.end()).unwrap_or(ep_m.end());
        if !boundary_ok(s, check_end) {
            continue;
        }
        let season = c.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        let episode = ep_m.as_str().parse::<i32>().ok();
        if let (Some(season), Some(episode)) = (season, episode) {
            let mut episode_end = valid_episode_end(
                episode,
                c.get(3).and_then(|m| m.as_str().parse::<i32>().ok()),
            );
            if episode_end.is_none() {
                episode_end = valid_episode_end(episode, continuation_episode(s, ep_m.end()));
            }
            return Some(EpisodeMarker {
                season: Some(season),
                episode,
                episode_end,
                span: (whole.start(), whole.end()),
                evidence: format!("se_marker:S{:02}E{:02}", season, episode),
            });
        }
    }
    // 2) Season 1 Episode 5
    for c in RE_SEASON_EP_WORDS.captures_iter(s) {
        let whole = c.get(0).unwrap();
        let Some(ep_m) = c.get(2) else { continue };
        if !boundary_ok(s, ep_m.end()) {
            continue;
        }
        let season = c.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        let episode = ep_m.as_str().parse::<i32>().ok();
        if let (Some(season), Some(episode)) = (season, episode) {
            return Some(EpisodeMarker {
                season: Some(season),
                episode,
                episode_end: None,
                span: (whole.start(), whole.end()),
                evidence: format!("season_episode_words:{}x{}", season, episode),
            });
        }
    }
    // 3) 第 2 季 第 08 集
    for c in RE_CN_SE.captures_iter(s) {
        let whole = c.get(0).unwrap();
        let Some(ep_m) = c.get(2) else { continue };
        // 该模式以「集」结尾，边界检查放在整段匹配之后。
        if !boundary_ok(s, whole.end()) {
            continue;
        }
        let season = c.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        let episode = ep_m.as_str().parse::<i32>().ok();
        if let (Some(season), Some(episode)) = (season, episode) {
            return Some(EpisodeMarker {
                season: Some(season),
                episode,
                episode_end: None,
                span: (whole.start(), whole.end()),
                evidence: format!("cn_season_episode:{}x{}", season, episode),
            });
        }
    }
    // 4) 1x02
    for c in RE_X.captures_iter(s) {
        let whole = c.get(0).unwrap();
        let Some(ep_m) = c.get(2) else { continue };
        if !boundary_ok(s, ep_m.end()) {
            continue;
        }
        let season = c.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        let episode = ep_m.as_str().parse::<i32>().ok();
        if let (Some(season), Some(episode)) = (season, episode) {
            return Some(EpisodeMarker {
                season: Some(season),
                episode,
                episode_end: None,
                span: (whole.start(), whole.end()),
                evidence: format!("x_marker:{}x{}", season, episode),
            });
        }
    }
    // 5) EP01 / 第08集 / E01（绝对集号）
    for (re, evidence) in [
        (&*RE_EP, "ep_marker"),
        (&*RE_CN_EP, "cn_episode_marker"),
        (&*RE_E, "e_marker"),
    ] {
        for c in re.captures_iter(s) {
            let whole = c.get(0).unwrap();
            let Some(ep_m) = c.get(1) else { continue };
            let check_end = if std::ptr::eq(re, &*RE_CN_EP) {
                whole.end()
            } else {
                ep_m.end()
            };
            if !boundary_ok(s, check_end) {
                continue;
            }
            if let Ok(episode) = ep_m.as_str().parse::<i32>() {
                return Some(EpisodeMarker {
                    season: None,
                    episode,
                    episode_end: None,
                    span: (whole.start(), whole.end()),
                    evidence: format!("{}:{}", evidence, episode),
                });
            }
        }
    }
    None
}

fn cn_numeral_to_int(s: &str) -> Option<i32> {
    let map = |c: char| match c {
        '零' | '〇' => Some(0),
        '一' => Some(1),
        '二' | '两' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    };
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let mut total = 0i32;
    let mut current = 0i32;
    for c in chars {
        match c {
            '十' => {
                total += if current == 0 { 10 } else { current * 10 };
                current = 0;
            }
            _ => current = map(c)?,
        }
    }
    Some(total + current)
}

/// 目录名是否表示某一季（Season 1 / S01 / 第一季 / Specials）。
pub fn parse_season_dir(dir: &str) -> Option<i32> {
    let trimmed = dir.trim();
    let lower = trimmed.to_lowercase();
    if matches!(lower.as_str(), "specials" | "sp" | "season 0" | "s00") {
        return Some(0);
    }
    if matches!(trimmed, "特别篇" | "番外篇" | "番外" | "花絮") {
        return Some(0);
    }
    if let Some(c) = RE_SEASON_DIR.captures(trimmed) {
        for idx in 1..=3 {
            if let Some(v) = c.get(idx).and_then(|m| m.as_str().parse::<i32>().ok()) {
                return Some(v);
            }
        }
    }
    // 第X季（中文数字）
    if let Some(rest) = trimmed.strip_prefix('第') {
        if let Some(num) = rest.strip_suffix('季') {
            return cn_numeral_to_int(num);
        }
    }
    None
}

fn join_title(tokens: &[String]) -> String {
    let joined = tokens.join(" ");
    let mut out = String::with_capacity(joined.len());
    let mut last_space = false;
    for c in joined.chars() {
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out.trim()
        .trim_matches(|c: char| {
            matches!(c, '-' | '_' | '.' | '[' | ']' | '(' | ')' | '{' | '}' | ' ')
        })
        .to_string()
}

/// 取前缀里的标题词元：去掉标记类词元，并弹出结尾的软标签（如 Extended）。
fn title_tokens_from(prefix: &[Token]) -> Vec<String> {
    let mut kept: Vec<(&str, Tok)> = prefix
        .iter()
        .filter(|t| !t.class.is_marker())
        .map(|t| (t.text.as_str(), t.class))
        .collect();
    while kept
        .last()
        .map(|(_, c)| *c == Tok::SoftTag)
        .unwrap_or(false)
    {
        kept.pop();
    }
    kept.into_iter().map(|(s, _)| s.to_string()).collect()
}

fn clean_dir_title(dir: &str) -> String {
    let pre = pre_normalize(dir);
    let tokens = tokenize(&pre);
    let cut = tokens
        .iter()
        .position(|t| t.class.is_marker())
        .unwrap_or(tokens.len());
    join_title(&title_tokens_from(&tokens[..cut]))
}

/// 标题归一化：NFKC + 小写 + 去标点空白（保留 CJK 与字母数字）。
pub fn normalize_for_match(s: &str) -> String {
    let nfkc: String = s.nfkc().collect::<String>().to_lowercase();
    let trimmed = nfkc.trim();
    let stripped = ["the ", "a ", "an "]
        .iter()
        .find_map(|art| trimmed.strip_prefix(art))
        .unwrap_or(trimmed);
    stripped.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn title_and_year(tokens: &[Token], limit: usize) -> (String, Option<i32>, Vec<String>) {
    let considered = &tokens[..limit.min(tokens.len())];
    let cut = considered
        .iter()
        .position(|t| t.class.is_marker())
        .unwrap_or(considered.len());
    let prefix = &considered[..cut];

    let mut text = title_tokens_from(prefix);

    let years: Vec<(usize, i32)> = tokens
        .iter()
        .enumerate()
        .filter_map(|(i, t)| match t.class {
            Tok::Year => t.text.parse::<i32>().ok().map(|v| (i, v)),
            _ => None,
        })
        .collect();

    let mut evidence = Vec::new();
    if !text.is_empty() {
        let cut_is_first_year = considered
            .get(cut)
            .map(|t| t.class == Tok::Year)
            .unwrap_or(false)
            && years.first().map(|(i, _)| *i == cut).unwrap_or(false);
        if years.len() >= 2 && cut_is_first_year {
            text.push(years[0].1.to_string());
            evidence.push(format!("title_keeps_year:{}", years[0].1));
            return (join_title(&text), Some(years[1].1), evidence);
        }
        let year = years.first().map(|(_, v)| *v);
        if let Some(y) = year {
            evidence.push(format!("year:{}", y));
        }
        return (join_title(&text), year, evidence);
    }

    // 前缀为空：只允许“首个词元是年份”的情况把年份并入标题；
    // 标题区域限制在第一个硬标签（分辨率/编码/来源）之前，绝不把发布组或声道数字当标题。
    if years.is_empty() {
        return (String::new(), None, evidence);
    }
    let first_hard = tokens
        .iter()
        .position(|t| t.class == Tok::HardTag)
        .unwrap_or(tokens.len());
    let region = &tokens[..first_hard];
    let mut text = title_tokens_from(region);
    let first_is_year = tokens
        .first()
        .map(|t| t.class == Tok::Year)
        .unwrap_or(false);
    if first_is_year {
        text.insert(0, years[0].1.to_string());
        evidence.push(format!("title_keeps_year:{}", years[0].1));
        if years.len() >= 2 {
            evidence.push(format!("year:{}", years[1].1));
            return (join_title(&text), Some(years[1].1), evidence);
        }
        // 只有一个年份候选：若后面还有标题词元，它就是年份；否则它就是标题。
        if text.len() > 1 {
            evidence.push(format!("year:{}", years[0].1));
            return (join_title(&text[1..]), Some(years[0].1), evidence);
        }
        return (join_title(&text), None, evidence);
    }
    evidence.push(format!("year:{}", years[0].1));
    (join_title(&text), Some(years[0].1), evidence)
}

fn neighbor_before(s: &str, start: usize) -> Option<char> {
    s[..start].chars().rev().find(|c| !c.is_whitespace())
}

fn neighbor_after(s: &str, end: usize) -> Option<char> {
    s[end..].chars().find(|c| !c.is_whitespace())
}

fn delimited_score(s: &str, t: &Token) -> u8 {
    let before = neighbor_before(s, t.start);
    let after = neighbor_after(s, t.end);
    let strong =
        |c: Option<char>| matches!(c, Some('-') | Some('[') | Some(']') | Some('(') | Some(')'));
    let weak = |c: Option<char>| matches!(c, Some(' ') | Some('.') | Some('_') | None | Some('　'));
    let b = if strong(before) {
        2
    } else if weak(before) {
        1
    } else {
        0
    };
    let a = if strong(after) {
        2
    } else if weak(after) {
        1
    } else {
        0
    };
    match (b, a) {
        (2, 2) => 3,
        (0, _) | (_, 0) => 1,
        _ => 2,
    }
}

/// 解析文件名。`parent_dir` / `grandparent_dir` 只传目录名（不含路径）。
pub fn parse_file_name(
    file_name: &str,
    parent_dir: Option<&str>,
    grandparent_dir: Option<&str>,
) -> ParsedName {
    let stem = strip_extension(file_name);
    let pre = pre_normalize(stem);
    let mut evidence: Vec<String> = Vec::new();

    let marker = find_episode_marker(&pre);
    let rest = match &marker {
        Some(m) => format!("{} {}", &pre[..m.span.0], &pre[m.span.1..]),
        None => pre.clone(),
    };
    let tokens = tokenize(&rest);

    let (mut title, year, mut season, mut episode, episode_end, mut is_series);
    let title_limit = match &marker {
        Some(m) => tokens.iter().filter(|t| t.start < m.span.0).count(),
        None => tokens.len(),
    };
    let (t, y, ev) = title_and_year(&tokens, title_limit);
    title = t;
    year = y;
    evidence.extend(ev);

    match &marker {
        Some(m) => {
            season = m.season;
            episode = Some(m.episode);
            episode_end = m.episode_end;
            is_series = true;
            evidence.push(m.evidence.clone());
            if title.is_empty() {
                title = parent_dir
                    .map(clean_dir_title)
                    .filter(|t| !t.is_empty())
                    .or_else(|| {
                        grandparent_dir
                            .map(clean_dir_title)
                            .filter(|t| !t.is_empty())
                    })
                    .unwrap_or_else(|| stem.to_string());
                evidence.push("title_from_dir".into());
            }
        }
        None => {
            season = None;
            episode = None;
            episode_end = None;
            is_series = false;
            if let Some(dir_season) = parent_dir.and_then(parse_season_dir) {
                // 裸集号只在前缀（第一个技术标记之前）里找，避免把声道数字、发布组数字当集号。
                let cut = tokens
                    .iter()
                    .position(|t| t.class.is_marker())
                    .unwrap_or(tokens.len());
                let mut best: Option<(u8, usize)> = None;
                for (i, tok) in tokens[..cut].iter().enumerate() {
                    if tok.class != Tok::Number {
                        continue;
                    }
                    let score = delimited_score(&rest, tok);
                    if best.map(|(s, _)| score >= s).unwrap_or(true) {
                        best = Some((score, i));
                    }
                }
                if let Some((_score, idx)) = best {
                    season = Some(dir_season);
                    episode = tokens[idx].text.parse::<i32>().ok();
                    is_series = true;
                    evidence.push(format!("season_dir:{}", dir_season));
                    evidence.push(format!("bare_episode:{}", tokens[idx].text));
                    let prefix_title = join_title(&title_tokens_from(&tokens[..idx]));
                    if !prefix_title.is_empty() {
                        title = prefix_title;
                    } else {
                        title = grandparent_dir
                            .map(clean_dir_title)
                            .filter(|t| !t.is_empty())
                            .unwrap_or_else(|| clean_dir_title(parent_dir.unwrap_or_default()));
                        evidence.push("title_from_dir".into());
                    }
                }
            }
            if title.is_empty() {
                title = parent_dir
                    .map(clean_dir_title)
                    .filter(|t| !t.is_empty())
                    .or_else(|| {
                        grandparent_dir
                            .map(clean_dir_title)
                            .filter(|t| !t.is_empty())
                    })
                    .or_else(|| tokens.first().map(|t| t.text.clone()))
                    .unwrap_or_else(|| stem.to_string());
                evidence.push("title_fallback".into());
            }
        }
    }

    let normalized_title = normalize_for_match(&title);

    let mut confidence = 0.55f32;
    if marker.is_some() {
        confidence += 0.25;
    } else if is_series {
        confidence += 0.10;
    }
    if year.is_some() {
        confidence += 0.12;
    }
    if season.is_some() && marker.as_ref().and_then(|m| m.season).is_none() {
        confidence += 0.06;
    }
    if title.chars().count() >= 2 {
        confidence += 0.05;
    } else {
        confidence -= 0.25;
    }
    let confidence = confidence.clamp(0.05, 0.98);

    ParsedName {
        title,
        normalized_title,
        year,
        season,
        episode,
        episode_end,
        is_series,
        confidence_x1000: (confidence * 1000.0).round() as i32,
        evidence,
        parser_version: PARSER_VERSION,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str) -> ParsedName {
        parse_file_name(name, None, None)
    }

    #[test]
    fn movie_with_year_and_tags() {
        let r = p("The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        assert_eq!(r.title, "The Matrix");
        assert_eq!(r.year, Some(1999));
        assert!(!r.is_series);
    }

    #[test]
    fn series_marker() {
        let r = p("Show.Name.S01E05.Episode.Title.1080p.WEB-DL.mkv");
        assert_eq!(r.title, "Show Name");
        assert_eq!(r.season, Some(1));
        assert_eq!(r.episode, Some(5));
        assert!(r.is_series);
    }

    #[test]
    fn double_episode() {
        let r = p("Show.S02E01-E02.720p.mkv");
        assert_eq!(r.season, Some(2));
        assert_eq!(r.episode, Some(1));
        assert_eq!(r.episode_end, Some(2));
    }

    #[test]
    fn chinese_season_episode() {
        let r = p("剧集名 第2季 第08集 1080p.mkv");
        assert_eq!(r.title, "剧集名");
        assert_eq!(r.season, Some(2));
        assert_eq!(r.episode, Some(8));
    }

    #[test]
    fn numeric_title_keeps_year_in_title() {
        let r = p("1917.2019.1080p.BluRay.mkv");
        assert_eq!(r.title, "1917");
        assert_eq!(r.year, Some(2019));
    }

    #[test]
    fn title_with_year_word() {
        let r = p("Blade.Runner.2049.2017.2160p.mkv");
        assert_eq!(r.title, "Blade Runner 2049");
        assert_eq!(r.year, Some(2017));
    }

    #[test]
    fn resolution_not_taken_as_episode() {
        let r = p("Movie.2019.1080p.mkv");
        assert_eq!(r.episode, None);
        assert_eq!(r.year, Some(2019));
    }

    #[test]
    fn x_marker_ignores_resolution() {
        let r = p("Show.1x02.1920x1080.mkv");
        assert_eq!(r.season, Some(1));
        assert_eq!(r.episode, Some(2));
    }

    #[test]
    fn bare_episode_in_season_dir() {
        let r = parse_file_name(
            "Show Name - 05 - Title.mkv",
            Some("Season 1"),
            Some("Show Name"),
        );
        assert_eq!(r.season, Some(1));
        assert_eq!(r.episode, Some(5));
        assert_eq!(r.title, "Show Name");
        assert!(r.is_series);
    }

    #[test]
    fn season_dir_chinese() {
        assert_eq!(parse_season_dir("第一季"), Some(1));
        assert_eq!(parse_season_dir("第十二季"), Some(12));
        assert_eq!(parse_season_dir("Season 3"), Some(3));
        assert_eq!(parse_season_dir("Specials"), Some(0));
        assert_eq!(parse_season_dir("Show Name"), None);
    }

    #[test]
    fn title_from_parent_when_marker_first() {
        let r = parse_file_name("S01E05.1080p.mkv", Some("Show Name"), None);
        assert_eq!(r.title, "Show Name");
        assert_eq!(r.season, Some(1));
    }

    #[test]
    fn only_year_is_title() {
        let r = p("1917.mkv");
        assert_eq!(r.title, "1917");
        assert_eq!(r.year, None);
    }

    #[test]
    fn web_word_in_title_is_kept() {
        let r = p("Web.of.Lies.S01E01.720p.mkv");
        assert_eq!(r.title, "Web of Lies");
    }

    #[test]
    fn normalize_for_match_strips_article_and_punct() {
        assert_eq!(normalize_for_match("The Matrix"), "matrix");
        assert_eq!(normalize_for_match("蜘蛛侠：纵横宇宙"), "蜘蛛侠纵横宇宙");
    }
}
