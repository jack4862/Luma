//! 混合检索：词法路（FTS5 BM25）+ 可选语义路 → RRF 融合 → 游标分页。
//!
//! 排序分数是排序信号，不是概率；查询不写入 `http_cache`，原始文本不进入日志。

use crate::context::SharedPorts;
use crate::ports::{ChunkView, SearchFilters};
use luma_domain::error::{DomainError, DomainResult};
use luma_domain::rrf::rrf_fuse;
use luma_domain::tokenizer::tokenize_query;
use luma_ipc::{SearchPage, SearchRequest, SearchResult};
use std::collections::HashMap;

fn fnv1a(data: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn query_hash(req: &SearchRequest) -> String {
    let key = format!(
        "{}|{:?}|{:?}|{:?}|{:?}",
        req.query.trim().to_lowercase(),
        req.kind,
        req.year,
        req.item_id,
        req.source_id
    );
    fnv1a(&key)
}

fn decode_cursor(cursor: Option<&str>, expected_hash: &str) -> DomainResult<usize> {
    let Some(cursor) = cursor else { return Ok(0) };
    let mut parts = cursor.splitn(2, ':');
    let hash = parts.next().unwrap_or("");
    let offset = parts.next().unwrap_or("");
    if hash != expected_hash {
        return Err(DomainError::Invalid("游标与查询不匹配".into()));
    }
    offset
        .parse::<usize>()
        .map_err(|_| DomainError::Invalid("游标格式错误".into()))
}

pub async fn search(ports: &SharedPorts, req: &SearchRequest) -> DomainResult<SearchPage> {
    let started = std::time::Instant::now();
    let limit = req.limit.unwrap_or(20).clamp(1, 50) as usize;
    let hash = query_hash(req);
    let offset = decode_cursor(req.cursor.as_deref(), &hash)?;
    let tokens = tokenize_query(&req.query);

    if tokens.tokens.is_empty() {
        return Ok(SearchPage {
            items: Vec::new(),
            next_cursor: None,
            query_hash: hash,
            semantic_available: false,
            degraded: "none".into(),
            took_ms: started.elapsed().as_millis() as i64,
        });
    }

    let filters = SearchFilters {
        item_id: req.item_id.clone(),
        kind: req.kind,
        year: req.year,
        source_id: req.source_id.clone(),
    };
    let pool = (limit + offset + 20).min(200) as i64;

    let lex: Vec<(i64, f64)> = if tokens.single_char {
        ports
            .chunks
            .like_search(&tokens.raw, &filters, pool)
            .await?
    } else {
        ports
            .chunks
            .lex_search(&tokens.fts_expression(), &filters, pool)
            .await?
    };
    let lex_keys: Vec<String> = lex.iter().map(|(id, _)| id.to_string()).collect();

    let mut sem_keys: Vec<String> = Vec::new();
    let mut semantic_available = false;
    if ports.vector.available() {
        if let Ok(Some(caps)) = ports.ai_runtime.capabilities().await {
            if caps.embedding_dim.is_some() {
                if let Ok(vectors) = ports
                    .ai_runtime
                    .embed(std::slice::from_ref(&req.query))
                    .await
                {
                    if let Some(vector) = vectors.first() {
                        if let Ok(hits) = ports.vector.query(vector, pool as usize).await {
                            semantic_available = true;
                            sem_keys = hits.iter().map(|(id, _)| id.to_string()).collect();
                        }
                    }
                }
            }
        }
    }

    let fused = rrf_fuse(&lex_keys, &sem_keys);
    let total = fused.len();
    let page: Vec<_> = fused.iter().skip(offset).take(limit).collect();
    let ids: Vec<i64> = page
        .iter()
        .filter_map(|f| f.key.parse::<i64>().ok())
        .collect();
    let views = ports.chunks.hydrate(&ids).await?;
    let by_id: HashMap<i64, ChunkView> = views.into_iter().map(|v| (v.chunk_id, v)).collect();

    let mut items = Vec::new();
    for fused in &page {
        let Ok(id) = fused.key.parse::<i64>() else {
            continue;
        };
        let Some(view) = by_id.get(&id) else { continue };
        items.push(SearchResult {
            chunk_id: id,
            item_id: view.item_id.clone(),
            item_title: view.item_title.clone(),
            item_kind: view.item_kind,
            year: view.year,
            poster_key: view.poster_key.clone(),
            dominant_color: view.dominant_color.clone(),
            file_id: Some(view.file_id.clone()),
            source_kind: view.source_kind.clone(),
            start_ms: view.start_ms,
            end_ms: view.end_ms,
            text: view.text.clone(),
            summary: view.summary.clone(),
            score: fused.score,
            lex_rank: fused.lex_rank.map(|r| r as i64),
            sem_rank: fused.sem_rank.map(|r| r as i64),
        });
    }

    let next_cursor = if offset + items.len() < total {
        Some(format!("{hash}:{}", offset + items.len()))
    } else {
        None
    };
    let degraded = if tokens.single_char {
        "like"
    } else if !semantic_available {
        "lexicalOnly"
    } else {
        "none"
    };

    Ok(SearchPage {
        items,
        next_cursor,
        query_hash: hash,
        semantic_available,
        degraded: degraded.into(),
        took_ms: started.elapsed().as_millis() as i64,
    })
}
