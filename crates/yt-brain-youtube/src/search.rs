use crate::json_extract::{extract_json_object, url_encode};
use crate::{http_get_text, VideoResult, YouTubeError};
use serde_json::Value;
use std::collections::HashSet;

const YT_INITIAL_DATA_MARKERS: &[&str] = &[
    "var ytInitialData =",
    "window[\"ytInitialData\"] =",
    "ytInitialData =",
];

/// Search public YouTube search results HTML (no API key required).
pub fn search_videos(query: &str, max_results: usize) -> Result<Vec<VideoResult>, YouTubeError> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(YouTubeError::InvalidQuery(
            "query cannot be empty".to_string(),
        ));
    }
    if max_results == 0 {
        return Ok(Vec::new());
    }

    let url = format!(
        "https://www.youtube.com/results?search_query={}&hl=en",
        url_encode(trimmed)
    );
    let html = http_get_text(&url)?;
    parse_search_html(&html, max_results)
}

/// Parse YouTube search results HTML by extracting and traversing `ytInitialData`.
pub fn parse_search_html(html: &str, max_results: usize) -> Result<Vec<VideoResult>, YouTubeError> {
    if max_results == 0 {
        return Ok(Vec::new());
    }
    let data = extract_json_object(html, YT_INITIAL_DATA_MARKERS)?;
    Ok(parse_yt_initial_data(&data, max_results))
}

/// Fetch videos from a public YouTube playlist URL (no API key required).
pub fn fetch_playlist_videos(
    playlist_url: &str,
    max_results: usize,
) -> Result<Vec<VideoResult>, YouTubeError> {
    if max_results == 0 {
        return Ok(Vec::new());
    }
    let html = http_get_text(playlist_url.trim())?;
    let data = extract_json_object(&html, YT_INITIAL_DATA_MARKERS)?;
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    collect_playlist_renderers(&data, max_results, &mut seen, &mut results);
    if results.is_empty() {
        collect_video_renderers(&data, max_results, &mut seen, &mut results);
    }
    Ok(results)
}

fn collect_playlist_renderers(
    node: &Value,
    max_results: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<VideoResult>,
) {
    if out.len() >= max_results {
        return;
    }
    match node {
        Value::Object(map) => {
            if let Some(pv) = map.get("playlistVideoRenderer") {
                if let Some(video) = parse_video_renderer(pv) {
                    if seen.insert(video.id.clone()) {
                        out.push(video);
                        if out.len() >= max_results {
                            return;
                        }
                    }
                }
            }
            for value in map.values() {
                collect_playlist_renderers(value, max_results, seen, out);
                if out.len() >= max_results {
                    return;
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_playlist_renderers(item, max_results, seen, out);
                if out.len() >= max_results {
                    return;
                }
            }
        }
        _ => {}
    }
}

/// Extract `VideoResult` entries from a parsed `ytInitialData` JSON tree.
pub fn parse_yt_initial_data(data: &Value, max_results: usize) -> Vec<VideoResult> {
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    if max_results > 0 {
        collect_video_renderers(data, max_results, &mut seen, &mut results);
    }
    results
}

fn collect_video_renderers(
    node: &Value,
    max_results: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<VideoResult>,
) {
    if out.len() >= max_results {
        return;
    }

    match node {
        Value::Object(map) => {
            for key in ["videoRenderer", "compactVideoRenderer"] {
                if let Some(vr) = map.get(key) {
                    if let Some(video) = parse_video_renderer(vr) {
                        if seen.insert(video.id.clone()) {
                            out.push(video);
                            if out.len() >= max_results {
                                return;
                            }
                        }
                    }
                }
            }
            for value in map.values() {
                collect_video_renderers(value, max_results, seen, out);
                if out.len() >= max_results {
                    return;
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_video_renderers(item, max_results, seen, out);
                if out.len() >= max_results {
                    return;
                }
            }
        }
        _ => {}
    }
}

fn parse_video_renderer(vr: &Value) -> Option<VideoResult> {
    let id = vr.get("videoId")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }

    let title = extract_text(vr.get("title"))?;
    let channel = extract_text(vr.get("ownerText"))
        .or_else(|| extract_text(vr.get("longBylineText")))
        .or_else(|| extract_text(vr.get("shortBylineText")))
        .unwrap_or_default();

    let duration_secs = extract_text(vr.get("lengthText")).and_then(|s| parse_duration_secs(&s));
    let description = vr
        .get("detailedMetadataSnippets")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|s| extract_text(s.get("snippetText")))
        .or_else(|| extract_text(vr.get("descriptionSnippet")));
    let url = format!("https://www.youtube.com/watch?v={id}");

    Some(VideoResult {
        id: id.to_string(),
        title,
        channel,
        duration_secs,
        description,
        url,
    })
}

fn extract_text(node: Option<&Value>) -> Option<String> {
    let node = node?;
    if let Some(simple) = node.get("simpleText").and_then(Value::as_str) {
        let trimmed = simple.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(runs) = node.get("runs").and_then(Value::as_array) {
        let combined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(Value::as_str))
            .collect();
        let trimmed = combined.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Parse a YouTube duration string like `"4:05"`, `"12:34"`, or `"1:02:03"` into seconds.
/// Rejects malformed values such as `"1:99"` or `"2:75:80"`.
pub fn parse_duration_secs(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parts: Result<Vec<u64>, _> = trimmed.split(':').map(|p| p.trim().parse::<u64>()).collect();
    let parts = parts.ok()?;
    match parts.as_slice() {
        [secs] => Some(*secs),
        [mins, secs] => {
            if *secs >= 60 {
                return None;
            }
            Some(mins.checked_mul(60)?.checked_add(*secs)?)
        }
        [hours, mins, secs] => {
            if *mins >= 60 || *secs >= 60 {
                return None;
            }
            Some(
                hours
                    .checked_mul(3600)?
                    .checked_add(mins.checked_mul(60)?)?
                    .checked_add(*secs)?,
            )
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_SEARCH_HTML: &str = r#"
    <!doctype html>
    <html>
      <body>
        <script>
          var ytInitialData = {
            "contents": {
              "twoColumnSearchResultsRenderer": {
                "primaryContents": {
                  "sectionListRenderer": {
                    "contents": [
                      {
                        "itemSectionRenderer": {
                          "contents": [
                            {
                              "videoRenderer": {
                                "videoId": "abc123def45",
                                "title": { "runs": [{ "text": "Rust Async Deep Dive" }] },
                                "ownerText": { "runs": [{ "text": "Systems Lab" }] },
                                "lengthText": { "simpleText": "1:02:03" }
                              }
                            },
                            {
                              "videoRenderer": {
                                "videoId": "abc123def45",
                                "title": { "simpleText": "Duplicate Should Be Skipped" },
                                "ownerText": { "simpleText": "Systems Lab" },
                                "lengthText": { "simpleText": "1:02:03" }
                              }
                            },
                            {
                              "videoRenderer": {
                                "videoId": "xyz987uvw65",
                                "title": { "simpleText": "SQLite FTS5 Explained" },
                                "longBylineText": { "runs": [{ "text": "DB Corner" }] },
                                "lengthText": { "simpleText": "14:25" }
                              }
                            },
                            {
                              "videoRenderer": {
                                "videoId": "live1111111",
                                "title": { "simpleText": "Live Coding Stream" },
                                "shortBylineText": { "simpleText": "Streamer" }
                              }
                            }
                          ]
                        }
                      }
                    ]
                  }
                }
              }
            }
          };
        </script>
      </body>
    </html>
    "#;

    #[test]
    fn parses_search_html_and_deduplicates() {
        let videos = parse_search_html(SAMPLE_SEARCH_HTML, 10).unwrap();
        assert_eq!(videos.len(), 3);

        assert_eq!(videos[0].id, "abc123def45");
        assert_eq!(videos[0].title, "Rust Async Deep Dive");
        assert_eq!(videos[0].channel, "Systems Lab");
        assert_eq!(videos[0].duration_secs, Some(3723));
        assert_eq!(
            videos[0].url,
            "https://www.youtube.com/watch?v=abc123def45"
        );

        assert_eq!(videos[1].id, "xyz987uvw65");
        assert_eq!(videos[1].channel, "DB Corner");
        assert_eq!(videos[1].duration_secs, Some(865));

        assert_eq!(videos[2].id, "live1111111");
        assert_eq!(videos[2].duration_secs, None);
    }

    #[test]
    fn respects_max_results() {
        let videos = parse_search_html(SAMPLE_SEARCH_HTML, 2).unwrap();
        assert_eq!(videos.len(), 2);
        assert_eq!(videos[1].id, "xyz987uvw65");
        assert!(parse_search_html(SAMPLE_SEARCH_HTML, 0).unwrap().is_empty());
    }

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration_secs("45"), Some(45));
        assert_eq!(parse_duration_secs("4:05"), Some(245));
        assert_eq!(parse_duration_secs("1:02:03"), Some(3723));
        assert_eq!(parse_duration_secs("1:99"), None);
        assert_eq!(parse_duration_secs("2:75:80"), None);
        assert_eq!(parse_duration_secs("LIVE"), None);
        assert_eq!(parse_duration_secs(""), None);
    }

    #[test]
    fn parses_compact_video_renderer() {
        let data: Value = serde_json::json!({
            "compactVideoRenderer": {
                "videoId": "cmp12345678",
                "title": { "simpleText": "Compact Video" },
                "shortBylineText": { "simpleText": "Channel X" },
                "lengthText": { "simpleText": "3:15" }
            }
        });
        let videos = parse_yt_initial_data(&data, 5);
        assert_eq!(videos.len(), 1);
        assert_eq!(videos[0].id, "cmp12345678");
        assert_eq!(videos[0].duration_secs, Some(195));
    }
}
