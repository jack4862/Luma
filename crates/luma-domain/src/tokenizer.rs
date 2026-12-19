//! 检索文本分词：CJK 连续串生成重叠双字，ASCII 生成小写词元。
//!
//! FTS5 的 unicode61 会把连续汉字当作单个长 token，短查询与任意子串召回很差，
//! 因此原文保留在 `text`，由这里生成 `search_text`，查询走同一套规则。

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2A6DF | 0x2A700..=0x2EBEF
    )
}

fn is_ascii_word(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// 生成写入 `search_text` 的词元序列（去重、保持首次出现顺序）。
pub fn tokenize(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push = |tok: String, out: &mut Vec<String>| {
        if !tok.is_empty() && !out.contains(&tok) {
            out.push(tok);
        }
    };

    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if is_cjk(c) {
            let start = i;
            while i < chars.len() && is_cjk(chars[i]) {
                i += 1;
            }
            let run = &chars[start..i];
            if run.len() == 1 {
                push(run[0].to_string(), &mut out);
            } else {
                for w in run.windows(2) {
                    push(w.iter().collect::<String>(), &mut out);
                }
            }
        } else if is_ascii_word(c) {
            let start = i;
            while i < chars.len() && is_ascii_word(chars[i]) {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect::<String>().to_lowercase();
            push(word, &mut out);
        } else {
            i += 1;
        }
    }
    out
}

/// `search_text` 字段内容。
pub fn build_search_text(text: &str) -> String {
    tokenize(text).join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryTokens {
    pub tokens: Vec<String>,
    /// 查询只含单个 CJK 字（或空）时，FTS 召回不可靠，应降级为限定范围 LIKE。
    pub single_char: bool,
    pub raw: String,
}

impl QueryTokens {
    /// FTS5 MATCH 表达式：每个词元用双引号包裹，词元间 OR。
    pub fn fts_expression(&self) -> String {
        self.tokens
            .iter()
            .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" OR ")
    }
}

pub fn tokenize_query(query: &str) -> QueryTokens {
    let trimmed = query.trim();
    let tokens = tokenize(trimmed);
    let has_multi = tokens.iter().any(|t| t.chars().count() >= 2);
    let single_char = tokens.is_empty() || !has_multi;
    QueryTokens {
        tokens,
        single_char,
        raw: trimmed.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_bigrams_overlap() {
        assert_eq!(tokenize("潮汐之后"), vec!["潮汐", "汐之", "之后"]);
    }

    #[test]
    fn mixed_text_keeps_ascii_lowercase() {
        let tokens = tokenize("The Matrix 1999 矩阵");
        assert!(tokens.contains(&"matrix".to_string()));
        assert!(tokens.contains(&"1999".to_string()));
        assert!(tokens.contains(&"矩阵".to_string()));
    }

    #[test]
    fn single_char_query_is_flagged() {
        let q = tokenize_query("潮");
        assert!(q.single_char);
        assert_eq!(q.tokens, vec!["潮"]);
        let q2 = tokenize_query("潮汐");
        assert!(!q2.single_char);
        assert_eq!(q2.fts_expression(), "\"潮汐\"");
    }

    #[test]
    fn empty_query() {
        let q = tokenize_query("   ");
        assert!(q.single_char);
        assert!(q.tokens.is_empty());
    }

    #[test]
    fn query_expression_is_or_joined() {
        let q = tokenize_query("潮汐之后");
        assert_eq!(q.fts_expression(), "\"潮汐\" OR \"汐之\" OR \"之后\"");
    }

    #[test]
    fn deduplicates_repeated_tokens() {
        assert_eq!(tokenize("aa aa"), vec!["aa"]);
    }
}
