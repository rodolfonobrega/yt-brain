pub mod chunker;
pub mod prompts;
pub mod rrf;

pub use chunker::{chunk_segments, format_timestamp, ChunkerConfig, SegmentInput, TranscriptChunk};
pub use prompts::{
    build_cited_rag_prompt, build_cross_video_synthesis_prompt, build_map_chunk_summary_prompt,
    build_reduce_video_summary_prompt, build_skill_export_prompt, ContextSnippet,
};
pub use rrf::{rrf_fuse, FusedHit, RankHit, DEFAULT_RRF_K};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_timestamp_mm_ss_and_hh_mm_ss() {
        assert_eq!(format_timestamp(0.0), "00:00");
        assert_eq!(format_timestamp(65.9), "01:05");
        assert_eq!(format_timestamp(3661.0), "01:01:01");
        assert_eq!(format_timestamp(-5.0), "00:00");
    }

    #[test]
    fn chunker_respects_size_overlap_and_timestamps() {
        let sentence = "Rust builds reliable and fast software with memory safety guarantees. ";
        // ~70 chars per segment => ~3500 chars total across 50 segments
        let segments: Vec<SegmentInput> = (0..50)
            .map(|i| SegmentInput {
                start_secs: (i * 5) as f64,
                duration_secs: 5.0,
                text: format!("S{i:02} {sentence}"),
            })
            .collect();

        let cfg = ChunkerConfig::default();
        let chunks = chunk_segments(&segments, &cfg);
        assert!(chunks.len() >= 3, "expected multiple chunks, got {}", chunks.len());
        assert_eq!(chunks[0].chunk_index, 0);
        assert_eq!(chunks[0].start_secs, 0.0);

        for chunk in &chunks {
            assert!(
                chunk.text.chars().count() <= cfg.max_chars,
                "chunk {} exceeded max_chars: {}",
                chunk.chunk_index,
                chunk.text.chars().count()
            );
            assert!(chunk.end_secs > chunk.start_secs);
        }

        // Consecutive chunks should overlap on at least one segment label (e.g. "S18")
        assert!(chunks[1].start_secs < chunks[0].end_secs);
        assert_eq!(chunks.last().unwrap().chunk_index, chunks.len() - 1);
    }

    #[test]
    fn chunker_empty_and_whitespace_segments() {
        let empty = vec![SegmentInput {
            start_secs: 0.0,
            duration_secs: 1.0,
            text: "   \n\t  ".to_string(),
        }];
        assert!(chunk_segments(&empty, &ChunkerConfig::default()).is_empty());
    }

    #[test]
    fn rrf_fuse_ranks_shared_hits_first() {
        let vec_hits = vec![
            RankHit { chunk_id: 1, score: 0.9 },
            RankHit { chunk_id: 2, score: 0.8 },
            RankHit { chunk_id: 3, score: 0.7 },
        ];
        let fts_hits = vec![
            RankHit { chunk_id: 3, score: 5.0 },
            RankHit { chunk_id: 2, score: 4.0 },
            RankHit { chunk_id: 4, score: 3.0 },
        ];

        let fused = rrf_fuse(&vec_hits, &fts_hits, DEFAULT_RRF_K, 3);
        assert_eq!(fused.len(), 3);
        // Both chunk 2 (ranks 2+2) and chunk 3 (ranks 3+1) appear in both lists;
        // 1/62 + 1/62 = 0.032258..., 1/63 + 1/61 = 0.032266... => chunk 3 edges out chunk 2!
        assert_eq!(fused[0].chunk_id, 3);
        assert_eq!(fused[0].vector_rank, Some(3));
        assert_eq!(fused[0].fts_rank, Some(1));
        assert_eq!(fused[1].chunk_id, 2);
        assert_eq!(fused[2].chunk_id, 1);
        assert_eq!(fused[2].fts_rank, None);
    }

    #[test]
    fn rrf_fuse_dedupes_within_list_and_respects_top_n() {
        let hits = vec![
            RankHit { chunk_id: 10, score: 1.0 },
            RankHit { chunk_id: 10, score: 0.9 },
        ];
        let fused = rrf_fuse(&hits, &[], 60, 5);
        assert_eq!(fused.len(), 1);
        assert!((fused[0].rrf_score - (1.0 / 61.0)).abs() < 1e-12);
        assert!(rrf_fuse(&hits, &[], 60, 0).is_empty());
    }

    #[test]
    fn prompt_builders_include_citation_instructions() {
        let map_p = build_map_chunk_summary_prompt("abc123", 125.0, "Some content");
        assert!(map_p.contains("[abc123 @ 02:05]"));
        assert!(map_p.contains("Some content"));

        let red_p = build_reduce_video_summary_prompt("abc123", "My Video", &["Point A".into()]);
        assert!(red_p.contains("My Video"));
        assert!(red_p.contains("[abc123 @ mm:ss]"));

        let syn_p = build_cross_video_synthesis_prompt(&[
            ("v1".into(), "One".into(), "S1".into()),
            ("v2".into(), "Two".into(), "S2".into()),
        ]);
        assert!(syn_p.contains("[v1]"));
        assert!(syn_p.contains("[v2]"));
        assert!(syn_p.contains("[video_id @ mm:ss]"));

        let rag_p = build_cited_rag_prompt(
            "How does it work?",
            &[ContextSnippet {
                video_id: "xyz".into(),
                title: Some("Demo".into()),
                start_secs: 90.0,
                text: "It uses SQLite.".into(),
            }],
            &[("user".into(), "Earlier Q".into())],
        );
        assert!(rag_p.contains("[xyz @ 01:30]"));
        assert!(rag_p.contains("[video_id @ mm:ss]"));
        assert!(rag_p.contains("Earlier Q"));
        assert!(rag_p.contains("How does it work?"));

        let skill_p = build_skill_export_prompt(
            "rust-async",
            Some("Practical Tokio patterns distilled from talks."),
            &[("abc123def45".into(), "Async Deep Dive".into(), "Use bounded channels [abc123def45 @ 04:12].".into())],
            Some("Avoid blocking the executor."),
        );
        assert!(skill_p.contains("name: rust-async"));
        assert!(skill_p.contains("## Cross-video synthesis"));
        assert!(skill_p.contains("[abc123def45 @ 04:12]"));
    }
}
