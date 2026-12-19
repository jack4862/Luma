//! 黄金语料与匹配评测。
//!
//! - 解析：标题/年份/季/集逐条断言（季集提取准确率门槛 ≥ 95%）。
//! - 匹配：在离线候选池上计算 Top-1 / Top-3 与错误自动绑定率。
//!   注意：候选池是固定评测集，不是真实 TMDB 响应；数字只对这套语料成立。

use luma_domain::parser::parse_file_name;
use luma_domain::scoring::{decide, rank, Candidate, CandidateKind, MatchState};
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoldenExpect {
    title: String,
    year: Option<i32>,
    season: Option<i32>,
    episode: Option<i32>,
    is_series: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoldenCase {
    id: String,
    file: String,
    parent: Option<String>,
    grandparent: Option<String>,
    expect: GoldenExpect,
    tmdb_id: Option<i64>,
    #[allow(dead_code)]
    category: String,
}

#[derive(Debug, Deserialize)]
struct GoldenFile {
    cases: Vec<GoldenCase>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCandidate {
    id: i64,
    kind: String,
    title: String,
    original_title: Option<String>,
    year: Option<i32>,
    popularity: f64,
    seasons: Vec<i32>,
}

#[derive(Debug, Deserialize)]
struct CandidateFile {
    candidates: Vec<RawCandidate>,
}

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn load_golden() -> GoldenFile {
    let raw = std::fs::read_to_string(fixture("fixtures/filenames/golden.json"))
        .expect("run `node tools/gen-fixtures.mjs` first");
    serde_json::from_str(&raw).expect("golden.json shape")
}

fn load_candidates() -> Vec<Candidate> {
    let raw = std::fs::read_to_string(fixture("fixtures/tmdb/candidates.json"))
        .expect("run `node tools/gen-fixtures.mjs` first");
    let file: CandidateFile = serde_json::from_str(&raw).expect("candidates.json shape");
    let max_pop = file
        .candidates
        .iter()
        .map(|c| c.popularity)
        .fold(1.0f64, f64::max);
    file.candidates
        .into_iter()
        .map(|c| Candidate {
            tmdb_id: c.id,
            kind: if c.kind == "series" {
                CandidateKind::Series
            } else {
                CandidateKind::Movie
            },
            title: c.title,
            original_title: c.original_title,
            year: c.year,
            popularity_prior: (c.popularity / max_pop).clamp(0.0, 1.0),
            seasons: c.seasons,
            poster_path: None,
            overview: None,
        })
        .collect()
}

#[test]
fn parser_matches_golden_corpus() {
    let golden = load_golden();
    assert!(
        golden.cases.len() >= 300,
        "golden corpus must have >= 300 cases"
    );

    let mut failures = Vec::new();
    let mut series_total = 0usize;
    let mut series_ok = 0usize;
    for case in &golden.cases {
        let parsed = parse_file_name(
            &case.file,
            case.parent.as_deref(),
            case.grandparent.as_deref(),
        );
        let mut ok = true;
        if parsed.title != case.expect.title {
            ok = false;
            failures.push(format!(
                "{} title: got {:?} want {:?} ({})",
                case.id, parsed.title, case.expect.title, case.file
            ));
        }
        if parsed.year != case.expect.year {
            ok = false;
            failures.push(format!(
                "{} year: got {:?} want {:?} ({})",
                case.id, parsed.year, case.expect.year, case.file
            ));
        }
        if case.expect.is_series {
            series_total += 1;
            if parsed.season == case.expect.season && parsed.episode == case.expect.episode {
                series_ok += 1;
            } else {
                failures.push(format!(
                    "{} season/episode: got {:?}/{:?} want {:?}/{:?} ({})",
                    case.id,
                    parsed.season,
                    parsed.episode,
                    case.expect.season,
                    case.expect.episode,
                    case.file
                ));
            }
        }
        if parsed.is_series != case.expect.is_series {
            ok = false;
            failures.push(format!(
                "{} is_series: got {} want {} ({})",
                case.id, parsed.is_series, case.expect.is_series, case.file
            ));
        }
        let _ = ok;
    }

    let accuracy = series_ok as f64 / series_total.max(1) as f64;
    println!(
        "parser golden: {} cases, season/episode accuracy {:.3} ({}/{})",
        golden.cases.len(),
        accuracy,
        series_ok,
        series_total
    );
    assert!(
        failures.is_empty(),
        "{} parse mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(
        accuracy >= 0.95,
        "season/episode accuracy {:.3} below 0.95",
        accuracy
    );
}

#[test]
fn matcher_meets_release_thresholds_on_offline_corpus() {
    let golden = load_golden();
    let candidates = load_candidates();

    let mut evaluated = 0usize;
    let mut top1 = 0usize;
    let mut top3 = 0usize;
    let mut auto = 0usize;
    let mut auto_wrong = 0usize;

    for case in &golden.cases {
        let Some(expected) = case.tmdb_id else {
            continue;
        };
        evaluated += 1;
        let parsed = parse_file_name(
            &case.file,
            case.parent.as_deref(),
            case.grandparent.as_deref(),
        );
        let ranked = rank(&parsed, &candidates);
        if ranked.first().map(|c| c.candidate.tmdb_id) == Some(expected) {
            top1 += 1;
        }
        if ranked
            .iter()
            .take(3)
            .any(|c| c.candidate.tmdb_id == expected)
        {
            top3 += 1;
        }
        let decision = decide(&parsed, &candidates);
        if decision.state == MatchState::Auto {
            auto += 1;
            if decision.best.as_ref().map(|c| c.candidate.tmdb_id) != Some(expected) {
                auto_wrong += 1;
                println!(
                    "auto-bound wrong: {} -> {:?}",
                    case.id,
                    decision.best.map(|b| b.candidate.tmdb_id)
                );
            }
        }
    }

    let top1_rate = top1 as f64 / evaluated.max(1) as f64;
    let top3_rate = top3 as f64 / evaluated.max(1) as f64;
    let wrong_rate = auto_wrong as f64 / auto.max(1) as f64;
    let coverage = auto as f64 / evaluated.max(1) as f64;
    println!(
        "match eval (offline corpus): evaluated={} top1={:.3} top3={:.3} auto={} auto_wrong={} wrong_rate={:.4} coverage={:.3}",
        evaluated, top1_rate, top3_rate, auto, auto_wrong, wrong_rate, coverage
    );

    assert!(evaluated >= 150, "eval set too small: {}", evaluated);
    assert!(top1_rate >= 0.90, "top1 {:.3} < 0.90", top1_rate);
    assert!(top3_rate >= 0.97, "top3 {:.3} < 0.97", top3_rate);
    assert!(
        wrong_rate < 0.005,
        "auto-bind error rate {:.4} >= 0.005",
        wrong_rate
    );
}
