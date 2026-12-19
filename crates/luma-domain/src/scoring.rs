//! 匹配评分：可调权重基线，不把公式当真理。
//!
//! auto 绑定：score ≥ 0.86 且 top1 - top2 ≥ 0.10 且无硬冲突
//! 待确认：  score ≥ 0.65 或仅存在硬冲突
//! 未匹配：  其余

use crate::parser::{normalize_for_match, ParsedName};
use serde::{Deserialize, Serialize};

pub const W_TITLE: f64 = 0.45;
pub const W_YEAR: f64 = 0.20;
pub const W_EPISODE: f64 = 0.20;
pub const W_POPULARITY: f64 = 0.10;
pub const W_ORIGINAL: f64 = 0.05;

pub const AUTO_THRESHOLD: f64 = 0.86;
pub const REVIEW_THRESHOLD: f64 = 0.65;
pub const AUTO_MARGIN: f64 = 0.10;

const GENERIC_TITLES: &[&str] = &[
    "movie",
    "video",
    "sample",
    "test",
    "demo",
    "trailer",
    "新视频",
    "视频",
    "电影",
    "测试",
    "未知",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CandidateKind {
    Movie,
    Series,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub tmdb_id: i64,
    pub kind: CandidateKind,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    /// 0..1 的先验（由适配器从 TMDB popularity 归一化）。
    pub popularity_prior: f64,
    /// 剧集可用季号；电影为空。
    pub seasons: Vec<i32>,
    /// 搜索结果自带的封面路径/地址（TMDB 相对路径或公开源绝对 HTTPS 地址），用于手动搜索展示。
    #[serde(default)]
    pub poster_path: Option<String>,
    /// 搜索结果自带的简介（可能为空）。
    #[serde(default)]
    pub overview: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScoreBreakdown {
    pub total: f64,
    pub title_similarity: f64,
    pub year_match: f64,
    pub episode_match: f64,
    pub popularity_prior: f64,
    pub original_title_match: f64,
    pub ambiguity_penalty: f64,
    pub hard_conflicts: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoredCandidate {
    pub candidate: Candidate,
    pub score: ScoreBreakdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum MatchState {
    Auto,
    /// 人工确认绑定。
    Manual,
    Review,
    Unmatched,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchDecision {
    pub state: MatchState,
    pub best: Option<ScoredCandidate>,
    pub runner_up: Option<ScoredCandidate>,
    pub margin: f64,
    pub reason: String,
}

fn dice_bigrams(a: &str, b: &str) -> f64 {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.len() < 2 || bc.len() < 2 {
        return if a == b { 1.0 } else { 0.0 };
    }
    let mut counts: std::collections::HashMap<(char, char), i32> = std::collections::HashMap::new();
    for w in ac.windows(2) {
        *counts.entry((w[0], w[1])).or_insert(0) += 1;
    }
    let mut inter = 0i32;
    for w in bc.windows(2) {
        if let Some(c) = counts.get_mut(&(w[0], w[1])) {
            if *c > 0 {
                *c -= 1;
                inter += 1;
            }
        }
    }
    (2.0 * inter as f64) / ((ac.len() - 1) as f64 + (bc.len() - 1) as f64)
}

/// 归一化后的字符串相似度：Dice 双字系数与包含关系取较大者。
pub fn string_similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let dice = dice_bigrams(a, b);
    let (min_len, max_len) = if a.len() < b.len() {
        (a.chars().count(), b.chars().count())
    } else {
        (b.chars().count(), a.chars().count())
    };
    let containment = if a.contains(b) || b.contains(a) {
        (min_len as f64 / max_len as f64) * 0.9
    } else {
        0.0
    };
    dice.max(containment)
}

pub fn title_similarity(a: &str, b: &str) -> f64 {
    string_similarity(&normalize_for_match(a), &normalize_for_match(b))
}

pub fn score_candidate(parsed: &ParsedName, c: &Candidate) -> ScoreBreakdown {
    let mut hard_conflicts: Vec<String> = Vec::new();

    let title_sim = title_similarity(&parsed.title, &c.title);
    let original_sim = match &c.original_title {
        Some(o) => title_similarity(&parsed.title, o),
        None => title_sim,
    };
    let best_title = title_sim.max(original_sim);

    if GENERIC_TITLES.contains(&parsed.normalized_title.as_str())
        || parsed.normalized_title.is_empty()
    {
        hard_conflicts.push("generic_title".into());
    }
    if best_title < 0.35 {
        hard_conflicts.push("title_only_generic_match".into());
    }

    let year_match = match (parsed.year, c.year) {
        (Some(p), Some(cy)) => {
            let d = (p - cy).abs();
            if d == 0 {
                1.0
            } else if d == 1 {
                0.5
            } else {
                hard_conflicts.push("year_gap".into());
                0.0
            }
        }
        (Some(_), None) => 0.6,
        (None, _) => 0.7,
    };

    let episode_match = match (parsed.is_series, c.kind) {
        (false, CandidateKind::Movie) => 1.0,
        (false, CandidateKind::Series) => {
            hard_conflicts.push("movie_vs_series".into());
            0.0
        }
        (true, CandidateKind::Movie) => {
            hard_conflicts.push("series_vs_movie".into());
            0.0
        }
        (true, CandidateKind::Series) => match parsed.season {
            Some(s) => {
                if c.seasons.is_empty() || c.seasons.contains(&s) {
                    1.0
                } else {
                    hard_conflicts.push("season_not_found".into());
                    0.0
                }
            }
            None => 0.8,
        },
    };

    let popularity = c.popularity_prior.clamp(0.0, 1.0);

    let total = W_TITLE * best_title
        + W_YEAR * year_match
        + W_EPISODE * episode_match
        + W_POPULARITY * popularity
        + W_ORIGINAL * original_sim;

    ScoreBreakdown {
        total,
        title_similarity: best_title,
        year_match,
        episode_match,
        popularity_prior: popularity,
        original_title_match: original_sim,
        ambiguity_penalty: 0.0,
        hard_conflicts,
    }
}

/// 按分数排序的候选列表（含歧义惩罚）。评测用它计算 Top-1 / Top-3。
/// 候选为空时直接返回空列表（调用方可能尚未配置 TMDB 或搜索失败）。
pub fn rank(parsed: &ParsedName, candidates: &[Candidate]) -> Vec<ScoredCandidate> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<ScoredCandidate> = candidates
        .iter()
        .map(|c| ScoredCandidate {
            candidate: c.clone(),
            score: score_candidate(parsed, c),
        })
        .collect();

    scored.sort_by(|a, b| {
        b.score
            .total
            .partial_cmp(&a.score.total)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.candidate.tmdb_id.cmp(&b.candidate.tmdb_id))
    });

    // 歧义惩罚：与最高分差距过小的次优候选扣分；最高分是否自动绑定由 margin 门槛决定。
    let best_total = scored[0].score.total;
    for (idx, sc) in scored.iter_mut().enumerate() {
        let gap = (best_total - sc.score.total).abs();
        let penalty = if idx == 0 {
            0.0
        } else if gap < 0.02 {
            0.10
        } else if gap < AUTO_MARGIN {
            0.05
        } else {
            0.0
        };
        sc.score.ambiguity_penalty = penalty;
        sc.score.total -= penalty;
    }

    scored.sort_by(|a, b| {
        b.score
            .total
            .partial_cmp(&a.score.total)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.candidate.tmdb_id.cmp(&b.candidate.tmdb_id))
    });
    scored
}

pub fn decide(parsed: &ParsedName, candidates: &[Candidate]) -> MatchDecision {
    if candidates.is_empty() {
        return MatchDecision {
            state: MatchState::Unmatched,
            best: None,
            runner_up: None,
            margin: 0.0,
            reason: "no_candidates".into(),
        };
    }

    let scored = rank(parsed, candidates);
    let best = scored[0].clone();
    let runner_up = scored.get(1).cloned();
    let margin = best.score.total - runner_up.as_ref().map(|r| r.score.total).unwrap_or(0.0);
    let has_conflict = !best.score.hard_conflicts.is_empty();

    let (state, reason) =
        if best.score.total >= AUTO_THRESHOLD && margin >= AUTO_MARGIN && !has_conflict {
            (MatchState::Auto, "auto_threshold_met".to_string())
        } else if best.score.total >= REVIEW_THRESHOLD || has_conflict {
            let why = if has_conflict {
                format!("hard_conflict:{}", best.score.hard_conflicts.join("+"))
            } else if margin < AUTO_MARGIN {
                "margin_too_small".to_string()
            } else {
                "below_auto_threshold".to_string()
            };
            (MatchState::Review, why)
        } else {
            (MatchState::Unmatched, "below_review_threshold".to_string())
        };

    MatchDecision {
        state,
        best: Some(best),
        runner_up,
        margin,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_file_name;

    fn movie(id: i64, title: &str, year: i32) -> Candidate {
        Candidate {
            tmdb_id: id,
            kind: CandidateKind::Movie,
            title: title.into(),
            original_title: None,
            year: Some(year),
            popularity_prior: 0.5,
            seasons: vec![],
            poster_path: None,
            overview: None,
        }
    }

    fn series(id: i64, title: &str, year: Option<i32>, seasons: Vec<i32>) -> Candidate {
        Candidate {
            tmdb_id: id,
            kind: CandidateKind::Series,
            title: title.into(),
            original_title: None,
            year,
            popularity_prior: 0.5,
            seasons,
            poster_path: None,
            overview: None,
        }
    }

    #[test]
    fn exact_movie_auto_binds() {
        let parsed = parse_file_name("The.Matrix.1999.1080p.BluRay.mkv", None, None);
        let d = decide(&parsed, &[movie(603, "The Matrix", 1999)]);
        assert_eq!(d.state, MatchState::Auto);
        assert!(d.best.unwrap().score.total >= AUTO_THRESHOLD);
    }

    #[test]
    fn same_title_year_disambiguates() {
        let parsed = parse_file_name("Dune.2021.1080p.mkv", None, None);
        let d = decide(&parsed, &[movie(1, "Dune", 1984), movie(2, "Dune", 2021)]);
        assert_eq!(d.state, MatchState::Auto);
        assert_eq!(d.best.unwrap().candidate.tmdb_id, 2);
    }

    #[test]
    fn same_title_without_year_needs_review() {
        let parsed = parse_file_name("Dune.1080p.mkv", None, None);
        let d = decide(&parsed, &[movie(1, "Dune", 1984), movie(2, "Dune", 2021)]);
        assert_eq!(d.state, MatchState::Review);
        assert!(d.margin < AUTO_MARGIN);
    }

    #[test]
    fn year_gap_is_hard_conflict() {
        let parsed = parse_file_name("Movie.2019.1080p.mkv", None, None);
        let d = decide(&parsed, &[movie(1, "Movie", 1999)]);
        assert_eq!(d.state, MatchState::Review);
        assert!(d
            .best
            .unwrap()
            .score
            .hard_conflicts
            .contains(&"year_gap".to_string()));
    }

    #[test]
    fn movie_file_never_auto_binds_series() {
        let parsed = parse_file_name("Show.2019.1080p.mkv", None, None);
        let d = decide(&parsed, &[series(1, "Show", Some(2019), vec![1])]);
        assert_ne!(d.state, MatchState::Auto);
        assert!(d
            .best
            .unwrap()
            .score
            .hard_conflicts
            .contains(&"movie_vs_series".to_string()));
    }

    #[test]
    fn missing_season_is_hard_conflict() {
        let parsed = parse_file_name("Show.S03E01.1080p.mkv", None, None);
        let d = decide(&parsed, &[series(1, "Show", None, vec![1, 2])]);
        assert!(d
            .best
            .unwrap()
            .score
            .hard_conflicts
            .contains(&"season_not_found".to_string()));
        assert_ne!(d.state, MatchState::Auto);
    }

    #[test]
    fn no_candidates_is_unmatched() {
        let parsed = parse_file_name("Anything.mkv", None, None);
        let d = decide(&parsed, &[]);
        assert_eq!(d.state, MatchState::Unmatched);
    }

    #[test]
    fn rank_without_candidates_returns_empty() {
        let parsed = parse_file_name("Anything.mkv", None, None);
        assert!(rank(&parsed, &[]).is_empty(), "空候选不得 panic 或返回元素");
    }

    #[test]
    fn similarity_handles_cjk_and_latin() {
        assert!((string_similarity("蜘蛛侠纵横宇宙", "蜘蛛侠纵横宇宙") - 1.0).abs() < 1e-9);
        assert!(string_similarity("蜘蛛侠纵横宇宙", "蜘蛛侠平行宇宙") >= 0.5);
        assert!(string_similarity("matrix", "matrix reloaded") > 0.5);
        assert_eq!(string_similarity("", "x"), 0.0);
    }
}
