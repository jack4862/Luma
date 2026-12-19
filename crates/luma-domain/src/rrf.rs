//! RRF 融合：词法路与语义路按排名倒数相加。它是排序信号，不是概率。

pub const RRF_K: f64 = 60.0;
pub const W_LEX: f64 = 0.55;
pub const W_SEM: f64 = 0.45;

#[derive(Debug, Clone, PartialEq)]
pub struct Fused {
    pub key: String,
    pub score: f64,
    pub lex_rank: Option<usize>,
    pub sem_rank: Option<usize>,
}

/// `lex` / `sem` 为按各自相关性排序的 key 序列（rank 从 1 开始）。
pub fn rrf_fuse(lex: &[String], sem: &[String]) -> Vec<Fused> {
    let mut fused: Vec<Fused> = Vec::new();

    for (i, key) in lex.iter().enumerate() {
        fused.push(Fused {
            key: key.clone(),
            score: W_LEX / (RRF_K + (i as f64 + 1.0)),
            lex_rank: Some(i + 1),
            sem_rank: None,
        });
    }
    for (i, key) in sem.iter().enumerate() {
        if let Some(existing) = fused.iter_mut().find(|f| &f.key == key) {
            existing.score += W_SEM / (RRF_K + (i as f64 + 1.0));
            existing.sem_rank = Some(i + 1);
        } else {
            fused.push(Fused {
                key: key.clone(),
                score: W_SEM / (RRF_K + (i as f64 + 1.0)),
                lex_rank: None,
                sem_rank: Some(i + 1),
            });
        }
    }

    // 只有一路存在时归一化到单路，避免语义路缺失时整体分数被压低。
    if lex.is_empty() && !sem.is_empty() {
        for f in fused.iter_mut() {
            f.score *= 1.0 / W_SEM;
        }
    } else if sem.is_empty() && !lex.is_empty() {
        for f in fused.iter_mut() {
            f.score *= 1.0 / W_LEX;
        }
    }

    fused.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.key.cmp(&b.key))
    });
    fused
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_list_is_normalized() {
        let lex = vec!["a".to_string(), "b".to_string()];
        let out = rrf_fuse(&lex, &[]);
        assert_eq!(out.len(), 2);
        assert!((out[0].score - 1.0 / (RRF_K + 1.0)).abs() < 1e-9);
        assert_eq!(out[0].key, "a");
    }

    #[test]
    fn both_lists_sum_and_keep_best_rank() {
        let lex = vec!["a".to_string(), "b".to_string()];
        let sem = vec!["b".to_string(), "a".to_string()];
        let out = rrf_fuse(&lex, &sem);
        let a = out.iter().find(|f| f.key == "a").unwrap();
        let b = out.iter().find(|f| f.key == "b").unwrap();
        assert_eq!(a.lex_rank, Some(1));
        assert_eq!(a.sem_rank, Some(2));
        assert!((a.score - b.score).abs() < 1e-4);
    }

    #[test]
    fn empty_inputs() {
        assert!(rrf_fuse(&[], &[]).is_empty());
    }
}
