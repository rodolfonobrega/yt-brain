use serde::{Deserialize, Serialize};

/// Configuration for transcript chunking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkerConfig {
    /// Target chunk size in characters (default: 1350, right in 1200..=1500).
    pub target_chars: usize,
    /// Hard upper bound before forcing a chunk flush (default: 1500).
    pub max_chars: usize,
    /// Approximate trailing character overlap carried into the next chunk (default: 200).
    pub overlap_chars: usize,
}

impl Default for ChunkerConfig {
    fn default() -> Self {
        Self {
            target_chars: 1350,
            max_chars: 1500,
            overlap_chars: 200,
        }
    }
}

/// Minimal transcript segment input for chunking.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SegmentInput {
    pub start_secs: f64,
    pub duration_secs: f64,
    pub text: String,
}

/// A chunk produced from consecutive transcript segments, preserving the start timestamp
/// for `[mm:ss]` citations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptChunk {
    pub chunk_index: usize,
    pub start_secs: f64,
    pub end_secs: f64,
    pub text: String,
}

/// Formats seconds as `mm:ss`, or `hh:mm:ss` when `secs >= 3600`.
pub fn format_timestamp(secs: f64) -> String {
    let total = if secs.is_finite() && secs > 0.0 {
        secs.floor() as u64
    } else {
        0
    };
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// Chunks timestamped transcript segments into overlapping windows of roughly `1200-1500` chars.
pub fn chunk_segments(segments: &[SegmentInput], config: &ChunkerConfig) -> Vec<TranscriptChunk> {
    let cleaned: Vec<SegmentInput> = segments
        .iter()
        .filter_map(|s| {
            let text = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                None
            } else {
                Some(SegmentInput {
                    start_secs: s.start_secs.max(0.0),
                    duration_secs: s.duration_secs.max(0.0),
                    text,
                })
            }
        })
        .collect();

    if cleaned.is_empty() {
        return Vec::new();
    }

    let target = config.target_chars.max(1);
    let max_chars = config.max_chars.max(target);
    let overlap = config.overlap_chars.min(target.saturating_sub(1));

    let mut chunks = Vec::new();
    let mut start_idx = 0usize;

    while start_idx < cleaned.len() {
        let mut cur_len = 0usize;
        let mut end_idx = start_idx;

        while end_idx < cleaned.len() {
            let seg_len = cleaned[end_idx].text.chars().count();
            let extra = if end_idx == start_idx { 0 } else { 1 };
            let next_len = cur_len + extra + seg_len;

            if end_idx > start_idx && next_len > max_chars {
                break;
            }
            cur_len = next_len;
            end_idx += 1;

            if cur_len >= target {
                break;
            }
        }

        let slice = &cleaned[start_idx..end_idx];
        let text = slice
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let start_secs = slice[0].start_secs;
        let last = &slice[slice.len() - 1];
        let end_secs = last.start_secs + last.duration_secs;

        chunks.push(TranscriptChunk {
            chunk_index: chunks.len(),
            start_secs,
            end_secs,
            text,
        });

        if end_idx >= cleaned.len() {
            break;
        }

        // Walk backward from end_idx to preserve ~overlap_chars of trailing context
        // while guaranteeing forward progress by at least one segment.
        let mut overlap_len = 0usize;
        let mut next_start = end_idx;
        while next_start > start_idx + 1 {
            let candidate_len = cleaned[next_start - 1].text.chars().count();
            if overlap_len + candidate_len > overlap && next_start < end_idx {
                break;
            }
            overlap_len += candidate_len + 1;
            next_start -= 1;
            if overlap_len >= overlap {
                break;
            }
        }
        start_idx = next_start.max(start_idx + 1);
    }

    chunks
}
