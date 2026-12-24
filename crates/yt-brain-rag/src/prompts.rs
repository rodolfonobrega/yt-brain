use serde::{Deserialize, Serialize};

use crate::chunker::format_timestamp;

/// A retrieved transcript excerpt passed into the cited RAG answer prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextSnippet {
    pub video_id: String,
    pub title: Option<String>,
    pub start_secs: f64,
    pub text: String,
}

/// Map step prompt: summarize a single transcript chunk while keeping concrete facts and timestamps.
pub fn build_map_chunk_summary_prompt(video_id: &str, start_secs: f64, chunk_text: &str) -> String {
    let ts = format_timestamp(start_secs);
    format!(
        "You are summarizing an excerpt from a YouTube video transcript.\n\
         Source: [{video_id} @ {ts}]\n\
         Instructions:\n\
         - Extract the key ideas, claims, steps, and concrete examples in concise bullet points.\n\
         - Preserve technical terms, numbers, and names accurately.\n\
         - Include the timestamp citation [{video_id} @ {ts}] for key facts.\n\
         - Do not invent information outside the excerpt.\n\n\
         Transcript excerpt:\n{chunk_text}"
    )
}

/// Reduce step prompt: consolidate chunk summaries into a coherent single-video summary.
pub fn build_reduce_video_summary_prompt(
    video_id: &str,
    title: &str,
    chunk_summaries: &[String],
) -> String {
    let joined = chunk_summaries
        .iter()
        .enumerate()
        .map(|(i, s)| format!("### Part {}\n{}", i + 1, s.trim()))
        .collect::<Vec<_>>()
        .join("\n\n");

    format!(
        "You are consolidating part-by-part notes into a structured summary of a single YouTube video.\n\
         Video: {title} ({video_id})\n\
         Instructions:\n\
         - Produce: (1) Executive Summary (2-3 sentences), (2) Key Takeaways (bulleted), (3) Notable Details/Steps.\n\
         - Keep existing [{video_id} @ mm:ss] citations where present.\n\
         - Remove duplicate points and stay faithful to the notes.\n\n\
         Notes:\n{joined}"
    )
}

/// Cross-video synthesis prompt: compare, connect, and synthesize summaries from multiple videos.
/// Each tuple is `(video_id, title, summary)`.
pub fn build_cross_video_synthesis_prompt(video_summaries: &[(String, String, String)]) -> String {
    let sections = video_summaries
        .iter()
        .map(|(vid, title, summary)| format!("## {title} [{vid}]\n{}", summary.trim()))
        .collect::<Vec<_>>()
        .join("\n\n");

    format!(
        "You are synthesizing knowledge across multiple YouTube videos in a research project.\n\
         Instructions:\n\
         - Identify shared themes and consensus across videos.\n\
         - Highlight contradictions, trade-offs, or unique perspectives.\n\
         - Provide an actionable synthesis referencing source videos with [video_id @ mm:ss] citations when available.\n\
         - Do not fabricate facts that are not supported by the video summaries below.\n\n\
         Video summaries:\n{sections}"
    )
}

/// Cited RAG Q&A prompt explicitly instructing `[video_id @ mm:ss]` inline citations.
/// `chat_history` contains optional `(role, content)` pairs from project-level RAG memory.
pub fn build_cited_rag_prompt(
    question: &str,
    snippets: &[ContextSnippet],
    chat_history: &[(String, String)],
) -> String {
    let context_block = if snippets.is_empty() {
        "(No relevant transcript excerpts were retrieved.)".to_string()
    } else {
        snippets
            .iter()
            .map(|s| {
                let ts = format_timestamp(s.start_secs);
                let title = s
                    .title
                    .as_deref()
                    .filter(|t| !t.is_empty())
                    .map(|t| format!(" ({t})"))
                    .unwrap_or_default();
                format!("[{} @ {}]{}\n{}", s.video_id, ts, title, s.text.trim())
            })
            .collect::<Vec<_>>()
            .join("\n\n---\n\n")
    };

    let history_block = if chat_history.is_empty() {
        String::new()
    } else {
        let lines = chat_history
            .iter()
            .map(|(role, content)| format!("{role}: {}", content.trim()))
            .collect::<Vec<_>>()
            .join("\n");
        format!("Recent project conversation:\n{lines}\n\n")
    };

    format!(
        "You are a research assistant answering questions strictly from the provided YouTube transcript excerpts.\n\
         Citation rules:\n\
         - Cite every factual claim inline using the exact format [video_id @ mm:ss].\n\
         - If the excerpts do not contain enough evidence to answer, say so clearly instead of guessing.\n\n\
         {history_block}Transcript excerpts:\n{context_block}\n\n\
         Question: {question}\n\
         Answer (with [video_id @ mm:ss] citations):"
    )
}

/// Skill export prompt: distill multiple videos in a project into a reusable Open Agent Skill (`SKILL.md`).
/// Each tuple in `video_sources` is `(video_id, title, summary_or_transcript)`.
pub fn build_skill_export_prompt(
    skill_name: &str,
    description: Option<&str>,
    video_sources: &[(String, String, String)],
    consolidated_summary: Option<&str>,
) -> String {
    let desc_hint = description
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .unwrap_or("Distilled workflow, rules, and concrete patterns extracted from indexed YouTube videos.");

    let consolidated_block = consolidated_summary
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("## Cross-video synthesis\n{s}\n\n"))
        .unwrap_or_default();

    let sources_block = video_sources
        .iter()
        .map(|(vid, title, content)| format!("### {title} [{vid}]\n{}", content.trim()))
        .collect::<Vec<_>>()
        .join("\n\n");

    format!(
        "You are distilling knowledge from multiple YouTube videos into a reusable Agent Skill (`SKILL.md`).\n\
         Target skill name: `{skill_name}`\n\
         Target description: {desc_hint}\n\n\
         Output rules:\n\
         - Output ONLY raw Markdown for `SKILL.md` (no surrounding commentary, no outer code fence).\n\
         - Start with valid YAML frontmatter:\n\
           ---\n\
           name: {skill_name}\n\
           description: <one crisp sentence saying what the skill does and when to use it>\n\
           ---\n\
         - Include these concise, actionable sections:\n\
           1. `## When to use`\n\
           2. `## Core rules & workflow` (step-by-step, concrete, ready for a coding agent to follow)\n\
           3. `## Pitfalls to avoid` (mistakes, trade-offs, or anti-patterns from the videos)\n\
           4. `## Source videos` (citing `[video_id @ mm:ss]` timestamps where available)\n\
         - Stay strictly faithful to the provided video content; do not invent facts.\n\n\
         {consolidated_block}Video material:\n{sources_block}"
    )
}
