pub mod json_extract;
pub mod search;
pub mod transcript;

use serde::{Deserialize, Serialize};
use std::fmt;

pub use search::{
    fetch_playlist_videos, parse_duration_secs, parse_search_html, parse_yt_initial_data,
    search_videos,
};
pub use transcript::{
    fetch_transcript, parse_caption_tracks, parse_caption_tracks_from_player_json,
    parse_transcript_json3, parse_transcript_payload, parse_transcript_xml, select_best_track,
    CaptionTrack,
};

/// A YouTube video returned from public search results.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoResult {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub duration_secs: Option<u64>,
    #[serde(default)]
    pub description: Option<String>,
    pub url: String,
}

/// A single timestamped segment from a video transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub start_secs: f64,
    pub duration_secs: f64,
    pub text: String,
}

/// Errors produced by `yt-brain-youtube`.
#[derive(Debug)]
pub enum YouTubeError {
    InvalidVideoId(String),
    InvalidQuery(String),
    Http(String),
    Parse(String),
    NoCaptions(String),
    Io(std::io::Error),
}

impl fmt::Display for YouTubeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidVideoId(s) => write!(f, "invalid YouTube video ID or URL: {s}"),
            Self::InvalidQuery(s) => write!(f, "invalid YouTube search query: {s}"),
            Self::Http(s) => write!(f, "YouTube HTTP error: {s}"),
            Self::Parse(s) => write!(f, "YouTube parse error: {s}"),
            Self::NoCaptions(s) => write!(f, "no captions available for video {s}"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for YouTubeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for YouTubeError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<serde_json::Error> for YouTubeError {
    fn from(err: serde_json::Error) -> Self {
        Self::Parse(err.to_string())
    }
}

/// Extract a canonical 11-character YouTube video ID from a URL or raw ID.
pub fn extract_video_id(input: &str) -> Result<String, YouTubeError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(YouTubeError::InvalidVideoId(input.to_string()));
    }

    if is_valid_video_id(trimmed) {
        return Ok(trimmed.to_string());
    }

    // Handle youtu.be/<id>
    if let Some(after) = strip_host_prefix(trimmed, "youtu.be/") {
        let candidate = take_id_token(after);
        if is_valid_video_id(candidate) {
            return Ok(candidate.to_string());
        }
    }

    // Handle watch?v=<id> and &v=<id>
    if let Some(query_start) = trimmed.find('?') {
        let query = &trimmed[query_start + 1..];
        let query = query.split('#').next().unwrap_or(query);
        for pair in query.split('&') {
            if let Some(val) = pair.strip_prefix("v=") {
                let candidate = take_id_token(val);
                if is_valid_video_id(candidate) {
                    return Ok(candidate.to_string());
                }
            }
        }
    }

    // Handle /shorts/<id>, /embed/<id>, /live/<id>, /v/<id>
    for marker in ["/shorts/", "/embed/", "/live/", "/v/"] {
        if let Some(idx) = trimmed.find(marker) {
            let after = &trimmed[idx + marker.len()..];
            let candidate = take_id_token(after);
            if is_valid_video_id(candidate) {
                return Ok(candidate.to_string());
            }
        }
    }

    Err(YouTubeError::InvalidVideoId(input.to_string()))
}

fn strip_host_prefix<'a>(url: &'a str, host_path: &str) -> Option<&'a str> {
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let without_www = without_scheme
        .strip_prefix("www.")
        .or_else(|| without_scheme.strip_prefix("m."))
        .unwrap_or(without_scheme);
    without_www.strip_prefix(host_path)
}

fn take_id_token(s: &str) -> &str {
    s.split(['?', '&', '#', '/']).next().unwrap_or(s)
}

fn is_valid_video_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn http_get_text(url: &str) -> Result<String, YouTubeError> {
    let resp = ureq::get(url)
        .set(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36",
        )
        .set("Accept-Language", "en-US,en;q=0.9")
        .call()
        .map_err(|e| YouTubeError::Http(e.to_string()))?;

    resp.into_string()
        .map_err(|e| YouTubeError::Http(format!("failed to read response body: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_id_variants() {
        assert_eq!(extract_video_id("dQw4w9WgXcQ").unwrap(), "dQw4w9WgXcQ");
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_video_id("https://m.youtube.com/watch?list=PL123&v=dQw4w9WgXcQ&t=42s").unwrap(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_video_id("https://youtu.be/dQw4w9WgXcQ?si=abc").unwrap(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/shorts/dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/embed/dQw4w9WgXcQ?autoplay=1").unwrap(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/live/dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
        assert!(extract_video_id("not-a-valid-id").is_err());
        assert!(extract_video_id("").is_err());
    }
}
