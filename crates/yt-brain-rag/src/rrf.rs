use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Default Reciprocal Rank Fusion smoothing constant.
pub const DEFAULT_RRF_K: usize = 60;

/// Ranked retrieval hit from either vector similarity or FTS5 BM25 search.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RankHit {
    pub chunk_id: i64,
    pub score: f32,
}

/// Fused retrieval result produced by [`rrf_fuse`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FusedHit {
    pub chunk_id: i64,
    pub rrf_score: f64,
    pub vector_rank: Option<usize>,
    pub fts_rank: Option<usize>,
}

/// Combines ranked vector and FTS5 hits using Reciprocal Rank Fusion:
/// `score(d) = sum(1 / (k + rank_i(d)))` where `rank_i` is 1-based.
pub fn rrf_fuse(
    vector_hits: &[RankHit],
    fts_hits: &[RankHit],
    k: usize,
    top_n: usize,
) -> Vec<FusedHit> {
    if top_n == 0 {
        return Vec::new();
    }

    let mut map: HashMap<i64, FusedHit> = HashMap::new();
    let k_f = k as f64;

    for (idx, hit) in vector_hits.iter().enumerate() {
        let rank = idx + 1;
        let entry = map.entry(hit.chunk_id).or_insert(FusedHit {
            chunk_id: hit.chunk_id,
            rrf_score: 0.0,
            vector_rank: None,
            fts_rank: None,
        });
        if entry.vector_rank.is_none() {
            entry.vector_rank = Some(rank);
            entry.rrf_score += 1.0 / (k_f + rank as f64);
        }
    }

    for (idx, hit) in fts_hits.iter().enumerate() {
        let rank = idx + 1;
        let entry = map.entry(hit.chunk_id).or_insert(FusedHit {
            chunk_id: hit.chunk_id,
            rrf_score: 0.0,
            vector_rank: None,
            fts_rank: None,
        });
        if entry.fts_rank.is_none() {
            entry.fts_rank = Some(rank);
            entry.rrf_score += 1.0 / (k_f + rank as f64);
        }
    }

    let mut fused: Vec<FusedHit> = map.into_values().collect();
    fused.sort_by(|a, b| {
        b.rrf_score
            .total_cmp(&a.rrf_score)
            .then_with(|| a.chunk_id.cmp(&b.chunk_id))
    });
    fused.truncate(top_n);
    fused
}
