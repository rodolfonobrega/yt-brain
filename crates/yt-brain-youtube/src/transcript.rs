use crate::json_extract::extract_json_object;
use crate::{extract_video_id, http_get_text, TranscriptSegment, YouTubeError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const PLAYER_RESPONSE_MARKERS: &[&str] = &[
    "var ytInitialPlayerResponse =",
    "window[\"ytInitialPlayerResponse\"] =",
    "ytInitialPlayerResponse =",
];

/// Metadata for a caption track from YouTube's `captionTracks` JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptionTrack {
    pub base_url: String,
    pub language_code: String,
    pub name: String,
    pub is_auto_generated: bool,
}

/// Fetch transcript segments for a YouTube video ID or URL.
///
/// Strategy:
/// 1. Fetch watch page HTML and parse `captionTracks` from `ytInitialPlayerResponse`.
/// 2. Select the best track matching `preferred_langs` (preferring manual over auto-generated).
/// 3. Download and parse the timedtext payload (JSON3 or XML).
/// 4. If HTTP captions are unavailable and `yt-dlp` is installed in `PATH`, fall back to
///    `yt-dlp --write-auto-sub --write-sub --skip-download --sub-format json3`.
pub fn fetch_transcript(
    video_id: &str,
    preferred_langs: &[&str],
) -> Result<Vec<TranscriptSegment>, YouTubeError> {
    let id = extract_video_id(video_id)?;

    // Primary: YouTube Innertube ANDROID client returns working timedtext URLs directly.
    let android_err = match fetch_transcript_via_innertube_android(&id, preferred_langs) {
        Ok(segments) if !segments.is_empty() => return Ok(segments),
        Ok(_) => YouTubeError::NoCaptions(id.clone()),
        Err(e) => e,
    };

    // Secondary: watch page HTML scraping.
    let http_err = match fetch_transcript_via_http(&id, preferred_langs) {
        Ok(segments) if !segments.is_empty() => return Ok(segments),
        Ok(_) => YouTubeError::NoCaptions(id.clone()),
        Err(e) => e,
    };

    // Tertiary: yt-dlp CLI if installed on PATH.
    let ytdlp_err = if has_yt_dlp() {
        match fetch_transcript_via_yt_dlp(&id, preferred_langs) {
            Ok(segments) if !segments.is_empty() => return Ok(segments),
            Ok(_) => Some(YouTubeError::NoCaptions(id.clone())),
            Err(e) => Some(e),
        }
    } else {
        None
    };

    // Prefer the most informative error (including yt-dlp diagnostics when available).
    match (android_err, http_err, ytdlp_err) {
        (YouTubeError::NoCaptions(_), YouTubeError::NoCaptions(_), Some(ye)) => Err(ye),
        (YouTubeError::NoCaptions(_), he, Some(ye)) if matches!(ye, YouTubeError::Http(_)) => {
            Err(YouTubeError::Http(format!("{he} (yt-dlp fallback: {ye})")))
        }
        (YouTubeError::NoCaptions(_), he, _) => Err(he),
        (ae, _, Some(ye)) if !matches!(ye, YouTubeError::NoCaptions(_)) => {
            Err(YouTubeError::Http(format!("{ae} (yt-dlp fallback: {ye})")))
        }
        (ae, _, _) => Err(ae),
    }
}

fn check_playability(player: &Value, video_id: &str) -> Result<(), YouTubeError> {
    if let Some(status) = player.get("playabilityStatus") {
        let state = status.get("status").and_then(Value::as_str).unwrap_or("");
        if !state.is_empty() && state != "OK" {
            let reason = status
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("video is unavailable");
            return Err(YouTubeError::Http(format!(
                "Video {video_id} unavailable ({state}): {reason}"
            )));
        }
    }
    Ok(())
}

fn order_tracks<'a>(tracks: &'a [CaptionTrack], preferred_langs: &[&str]) -> Vec<&'a CaptionTrack> {
    let mut ordered = Vec::with_capacity(tracks.len());
    if let Some(best) = select_best_track(tracks, preferred_langs) {
        ordered.push(best);
    }
    for t in tracks {
        if !ordered.iter().any(|o| std::ptr::eq(*o, t)) {
            ordered.push(t);
        }
    }
    ordered
}

fn fetch_transcript_via_innertube_android(
    video_id: &str,
    preferred_langs: &[&str],
) -> Result<Vec<TranscriptSegment>, YouTubeError> {
    const ANDROID_UA: &str = "com.google.android.youtube/20.10.38 (Linux; U; Android 14) gzip";
    let body = serde_json::json!({
        "context": {
            "client": {
                "clientName": "ANDROID",
                "clientVersion": "20.10.38",
                "hl": "en",
                "gl": "US"
            }
        },
        "videoId": video_id
    });

    let resp = ureq::post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .set("Content-Type", "application/json")
        .set("User-Agent", ANDROID_UA)
        .send_string(&body.to_string())
        .map_err(|e| YouTubeError::Http(e.to_string()))?;

    let raw = resp
        .into_string()
        .map_err(|e| YouTubeError::Http(format!("failed to read Innertube response: {e}")))?;
    let player: Value = serde_json::from_str(&raw)?;
    check_playability(&player, video_id)?;
    let tracks = parse_caption_tracks_from_player_json(&player)?;
    if tracks.is_empty() {
        return Err(YouTubeError::NoCaptions(video_id.to_string()));
    }

    let fetch_caption = |url: &str| -> Result<String, YouTubeError> {
        ureq::get(url)
            .set("User-Agent", ANDROID_UA)
            .call()
            .map_err(|e| YouTubeError::Http(e.to_string()))?
            .into_string()
            .map_err(|e| YouTubeError::Http(format!("failed to read caption payload: {e}")))
    };

    let mut last_err = None;
    for track in order_tracks(&tracks, preferred_langs) {
        let caption_url = ensure_json3_param(&track.base_url);
        if let Ok(payload) = fetch_caption(&caption_url) {
            if let Ok(segments) = parse_transcript_payload(&payload) {
                if !segments.is_empty() {
                    return Ok(segments);
                }
            }
        }
        if caption_url != track.base_url {
            match fetch_caption(&track.base_url).and_then(|p| parse_transcript_payload(&p)) {
                Ok(segments) if !segments.is_empty() => return Ok(segments),
                Ok(_) => {}
                Err(e) => last_err = Some(e),
            }
        }
    }

    Err(last_err.unwrap_or_else(|| YouTubeError::NoCaptions(video_id.to_string())))
}

fn fetch_transcript_via_http(
    video_id: &str,
    preferred_langs: &[&str],
) -> Result<Vec<TranscriptSegment>, YouTubeError> {
    let watch_url = format!("https://www.youtube.com/watch?v={video_id}&hl=en");
    let html = http_get_text(&watch_url)?;
    let player = extract_json_object(&html, PLAYER_RESPONSE_MARKERS)?;
    check_playability(&player, video_id)?;
    let tracks = parse_caption_tracks_from_player_json(&player)?;
    if tracks.is_empty() {
        return Err(YouTubeError::NoCaptions(video_id.to_string()));
    }

    let mut last_err = None;
    for track in order_tracks(&tracks, preferred_langs) {
        let caption_url = ensure_json3_param(&track.base_url);
        if let Ok(payload) = http_get_text(&caption_url) {
            if let Ok(segments) = parse_transcript_payload(&payload) {
                if !segments.is_empty() {
                    return Ok(segments);
                }
            }
        }
        // Retry original base_url in case the endpoint dislikes fmt=json3.
        if caption_url != track.base_url {
            match http_get_text(&track.base_url).and_then(|p| parse_transcript_payload(&p)) {
                Ok(segments) if !segments.is_empty() => return Ok(segments),
                Ok(_) => {}
                Err(e) => last_err = Some(e),
            }
        }
    }
    Err(last_err.unwrap_or_else(|| YouTubeError::NoCaptions(video_id.to_string())))
}

fn ensure_json3_param(url: &str) -> String {
    if url.contains("fmt=") {
        url.to_string()
    } else if url.contains('?') {
        format!("{url}&fmt=json3")
    } else {
        format!("{url}?fmt=json3")
    }
}

/// Extract caption tracks from YouTube watch page HTML.
pub fn parse_caption_tracks(html: &str) -> Result<Vec<CaptionTrack>, YouTubeError> {
    let player = extract_json_object(html, PLAYER_RESPONSE_MARKERS)?;
    parse_caption_tracks_from_player_json(&player)
}

/// Extract caption tracks from a parsed `ytInitialPlayerResponse` JSON value.
pub fn parse_caption_tracks_from_player_json(
    player: &Value,
) -> Result<Vec<CaptionTrack>, YouTubeError> {
    let Some(arr) = player
        .get("captions")
        .and_then(|c| c.get("playerCaptionsTracklistRenderer"))
        .and_then(|r| r.get("captionTracks"))
        .and_then(Value::as_array)
    else {
        return Ok(Vec::new());
    };

    let mut tracks = Vec::new();
    for item in arr {
        let Some(base_url) = item.get("baseUrl").and_then(Value::as_str) else {
            continue;
        };
        let Some(language_code) = item.get("languageCode").and_then(Value::as_str) else {
            continue;
        };
        let name = item
            .get("name")
            .and_then(|n| {
                n.get("simpleText").and_then(Value::as_str).or_else(|| {
                    n.get("runs")
                        .and_then(Value::as_array)
                        .and_then(|runs| runs.first())
                        .and_then(|r| r.get("text"))
                        .and_then(Value::as_str)
                })
            })
            .unwrap_or(language_code)
            .to_string();
        let is_auto_generated = item
            .get("kind")
            .and_then(Value::as_str)
            .is_some_and(|k| k == "asr");

        tracks.push(CaptionTrack {
            base_url: base_url.to_string(),
            language_code: language_code.to_string(),
            name,
            is_auto_generated,
        });
    }

    Ok(tracks)
}

/// Select the best matching caption track for `preferred_langs`.
/// Prefers exact language match over prefix match, and manual captions over auto-generated (`asr`).
pub fn select_best_track<'a>(
    tracks: &'a [CaptionTrack],
    preferred_langs: &[&str],
) -> Option<&'a CaptionTrack> {
    if tracks.is_empty() {
        return None;
    }

    for pref in preferred_langs {
        let pref_lower = pref.trim().to_ascii_lowercase();
        if pref_lower.is_empty() {
            continue;
        }
        // Exact match: manual first, then auto
        if let Some(t) = tracks
            .iter()
            .find(|t| !t.is_auto_generated && t.language_code.to_ascii_lowercase() == pref_lower)
        {
            return Some(t);
        }
        if let Some(t) = tracks
            .iter()
            .find(|t| t.language_code.to_ascii_lowercase() == pref_lower)
        {
            return Some(t);
        }
        // Prefix match (e.g. "pt" matches "pt-BR"): manual first, then auto
        let prefix = format!("{pref_lower}-");
        if let Some(t) = tracks.iter().find(|t| {
            !t.is_auto_generated && t.language_code.to_ascii_lowercase().starts_with(&prefix)
        }) {
            return Some(t);
        }
        if let Some(t) = tracks
            .iter()
            .find(|t| t.language_code.to_ascii_lowercase().starts_with(&prefix))
        {
            return Some(t);
        }
    }

    // Fallback: first manual track, else first available track.
    tracks
        .iter()
        .find(|t| !t.is_auto_generated)
        .or_else(|| tracks.first())
}

/// Parse either a JSON3 or XML timedtext payload, auto-detecting by leading character.
pub fn parse_transcript_payload(payload: &str) -> Result<Vec<TranscriptSegment>, YouTubeError> {
    let trimmed = payload.trim_start();
    if trimmed.starts_with('{') {
        parse_transcript_json3(trimmed)
    } else if trimmed.starts_with('<') {
        parse_transcript_xml(trimmed)
    } else {
        Err(YouTubeError::Parse(
            "unrecognized transcript payload format".to_string(),
        ))
    }
}

/// Parse YouTube JSON3 timedtext (`{"events": [{"tStartMs": ..., "dDurationMs": ..., "segs": [{"utf8": "..."}]}]}`).
pub fn parse_transcript_json3(json: &str) -> Result<Vec<TranscriptSegment>, YouTubeError> {
    let root: Value = serde_json::from_str(json)?;
    let Some(events) = root.get("events").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };

    let mut segments = Vec::new();
    for event in events {
        let Some(segs) = event.get("segs").and_then(Value::as_array) else {
            continue;
        };
        let mut raw_text = String::new();
        for seg in segs {
            if let Some(utf8) = seg.get("utf8").and_then(Value::as_str) {
                raw_text.push_str(utf8);
            }
        }
        let text = normalize_whitespace(&unescape_html_entities(&raw_text));
        if text.is_empty() {
            continue;
        }
        let start_ms = event
            .get("tStartMs")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let dur_ms = event
            .get("dDurationMs")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);

        segments.push(TranscriptSegment {
            start_secs: start_ms / 1000.0,
            duration_secs: dur_ms / 1000.0,
            text,
        });
    }

    Ok(segments)
}

/// Parse YouTube XML timedtext (supports both `<text start="" dur="">` and `<p t="" d="">` srv3 formats).
pub fn parse_transcript_xml(xml: &str) -> Result<Vec<TranscriptSegment>, YouTubeError> {
    let mut segments = Vec::new();
    if let Ok(text_segs) = parse_xml_tag_segments(xml, "text", false) {
        if !text_segs.is_empty() {
            segments = text_segs;
        }
    }
    if segments.is_empty() {
        segments = parse_xml_tag_segments(xml, "p", true)?;
    }
    Ok(segments)
}

fn parse_xml_tag_segments(
    xml: &str,
    tag_name: &str,
    times_in_ms: bool,
) -> Result<Vec<TranscriptSegment>, YouTubeError> {
    let open_prefix = format!("<{tag_name}");
    let close_tag = format!("</{tag_name}>");
    let mut segments = Vec::new();
    let mut cursor = 0;

    while let Some(rel) = xml[cursor..].find(&open_prefix) {
        let tag_start = cursor + rel;
        let after_name = tag_start + open_prefix.len();
        // Ensure tag boundary (space, '>', or '/')
        let next_char = xml[after_name..].chars().next();
        if !matches!(next_char, Some(' ') | Some('\t') | Some('\n') | Some('\r') | Some('>') | Some('/'))
        {
            cursor = after_name;
            continue;
        }

        let Some(gt_rel) = xml[after_name..].find('>') else {
            break;
        };
        let attrs_end = after_name + gt_rel;
        let attrs = &xml[after_name..attrs_end];

        // Self-closing empty tag
        if attrs.trim_end().ends_with('/') {
            cursor = attrs_end + 1;
            continue;
        }

        let content_start = attrs_end + 1;
        let Some(close_rel) = xml[content_start..].find(&close_tag) else {
            break;
        };
        let content = &xml[content_start..content_start + close_rel];
        cursor = content_start + close_rel + close_tag.len();

        let (start_secs, duration_secs) = if times_in_ms {
            let t = parse_xml_attr(attrs, "t")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0);
            let d = parse_xml_attr(attrs, "d")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0);
            (t / 1000.0, d / 1000.0)
        } else {
            let s = parse_xml_attr(attrs, "start")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0);
            let d = parse_xml_attr(attrs, "dur")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or(0.0);
            (s, d)
        };

        let stripped = strip_xml_tags(content);
        let text = normalize_whitespace(&unescape_html_entities(&stripped));
        if text.is_empty() {
            continue;
        }

        segments.push(TranscriptSegment {
            start_secs,
            duration_secs,
            text,
        });
    }

    Ok(segments)
}

fn parse_xml_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let double_key = format!("{name}=\"");
    if let Some(pos) = attrs.find(&double_key) {
        let start = pos + double_key.len();
        let end = attrs[start..].find('"')?;
        return Some(&attrs[start..start + end]);
    }
    let single_key = format!("{name}='");
    if let Some(pos) = attrs.find(&single_key) {
        let start = pos + single_key.len();
        let end = attrs[start..].find('\'')?;
        return Some(&attrs[start..start + end]);
    }
    None
}

fn strip_xml_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn normalize_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Unescape common named and numeric HTML/XML entities.
pub fn unescape_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        if let Some(semi) = after_amp.find(';') {
            let entity = &after_amp[..semi];
            if let Some(decoded) = decode_entity(entity) {
                out.push_str(&decoded);
                rest = &after_amp[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
    out
}

fn decode_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        "nbsp" => Some(" ".to_string()),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            let code = u32::from_str_radix(&entity[2..], 16).ok()?;
            char::from_u32(code).map(|c| c.to_string())
        }
        _ if entity.starts_with('#') => {
            let code = entity[1..].parse::<u32>().ok()?;
            char::from_u32(code).map(|c| c.to_string())
        }
        _ => None,
    }
}

fn has_yt_dlp() -> bool {
    Command::new("yt-dlp")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

struct TempDirGuard(std::path::PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pick_best_json3_file(
    dir: &std::path::Path,
    preferred_langs: &[&str],
) -> Option<std::path::PathBuf> {
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json3"))
        .collect();
    if files.is_empty() {
        return None;
    }
    files.sort();
    for pref in preferred_langs {
        let p_lower = pref.trim().to_ascii_lowercase();
        if p_lower.is_empty() {
            continue;
        }
        let exact = format!(".{p_lower}.json3");
        if let Some(hit) = files.iter().find(|f| {
            f.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(&exact))
        }) {
            return Some(hit.clone());
        }
        let prefix = format!(".{p_lower}-");
        if let Some(hit) = files.iter().find(|f| {
            f.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.to_ascii_lowercase().contains(&prefix))
        }) {
            return Some(hit.clone());
        }
    }
    files.into_iter().next()
}

fn fetch_transcript_via_yt_dlp(
    video_id: &str,
    preferred_langs: &[&str],
) -> Result<Vec<TranscriptSegment>, YouTubeError> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir =
        std::env::temp_dir().join(format!("yt-brain-ytdlp-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir)?;
    let _guard = TempDirGuard(tmp_dir.clone());

    let lang_arg = if preferred_langs.is_empty() {
        "en".to_string()
    } else {
        preferred_langs.join(",")
    };
    let url = format!("https://www.youtube.com/watch?v={video_id}");
    let output_template = tmp_dir.join("%(id)s.%(ext)s");

    let mut child = Command::new("yt-dlp")
        .args([
            "--write-auto-sub",
            "--write-sub",
            "--skip-download",
            "--sub-format",
            "json3",
            "--sub-lang",
            &lang_arg,
            "-o",
            output_template.to_string_lossy().as_ref(),
            &url,
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;

    let start = std::time::Instant::now();
    let timeout = std::time::Duration::from_secs(60);
    let status = loop {
        match child.try_wait()? {
            Some(s) => break s,
            None => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(YouTubeError::Http(
                        "yt-dlp timed out after 60s.".to_string(),
                    ));
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    };

    if !status.success() {
        let mut stderr_buf = Vec::new();
        if let Some(err) = child.stderr.take() {
            use std::io::Read;
            let _ = err.take(2048).read_to_end(&mut stderr_buf);
        }
        return Err(YouTubeError::Http(format!(
            "yt-dlp exited with status {}: {}",
            status,
            String::from_utf8_lossy(&stderr_buf).trim()
        )));
    }

    match pick_best_json3_file(&tmp_dir, preferred_langs) {
        Some(path) => {
            let content = std::fs::read_to_string(path)?;
            parse_transcript_json3(&content)
        }
        None => Err(YouTubeError::NoCaptions(video_id.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_WATCH_HTML: &str = r#"
    <!doctype html>
    <html>
      <body>
        <script>
          var ytInitialPlayerResponse = {
            "captions": {
              "playerCaptionsTracklistRenderer": {
                "captionTracks": [
                  {
                    "baseUrl": "https://www.youtube.com/api/timedtext?v=abc&lang=en",
                    "languageCode": "en",
                    "name": { "simpleText": "English (auto-generated)" },
                    "kind": "asr"
                  },
                  {
                    "baseUrl": "https://www.youtube.com/api/timedtext?v=abc&lang=en-manual",
                    "languageCode": "en",
                    "name": { "simpleText": "English" }
                  },
                  {
                    "baseUrl": "https://www.youtube.com/api/timedtext?v=abc&lang=pt-BR",
                    "languageCode": "pt-BR",
                    "name": { "runs": [{ "text": "Portuguese (Brazil)" }] }
                  }
                ]
              }
            }
          };
        </script>
      </body>
    </html>
    "#;

    const SAMPLE_JSON3: &str = r#"
    {
      "events": [
        { "tStartMs": 0, "dDurationMs": 2500, "segs": [{ "utf8": "Hello " }, { "utf8": "world\n" }] },
        { "tStartMs": 2500, "dDurationMs": 3000, "segs": [{ "utf8": "   " }] },
        { "tStartMs": 5500, "dDurationMs": 4200, "segs": [{ "utf8": "Rust &amp; SQLite" }] }
      ]
    }
    "#;

    const SAMPLE_XML: &str = r#"
    <?xml version="1.0" encoding="utf-8" ?>
    <transcript>
      <text start="0.0" dur="3.5">First line with &amp;amp; entity</text>
      <text start="3.5" dur="2.25">It&#39;s a &quot;test&quot; &lt;ok&gt;</text>
      <text start="5.75" dur="1.0">   </text>
    </transcript>
    "#;

    const SAMPLE_SRV3_XML: &str = r#"
    <timedtext format="3">
      <body>
        <p t="1200" d="2800"><s>Hello</s> <s>SRV3</s></p>
        <p t="4000" d="1500">Second&#x20;segment</p>
      </body>
    </timedtext>
    "#;

    #[test]
    fn parses_caption_tracks_and_selects_best() {
        let tracks = parse_caption_tracks(SAMPLE_WATCH_HTML).unwrap();
        assert_eq!(tracks.len(), 3);
        assert!(tracks[0].is_auto_generated);
        assert!(!tracks[1].is_auto_generated);
        assert_eq!(tracks[2].name, "Portuguese (Brazil)");

        // Prefers manual over auto for exact match
        let en = select_best_track(&tracks, &["en"]).unwrap();
        assert_eq!(en.base_url, "https://www.youtube.com/api/timedtext?v=abc&lang=en-manual");

        // Prefix match: "pt" matches "pt-BR"
        let pt = select_best_track(&tracks, &["pt", "en"]).unwrap();
        assert_eq!(pt.language_code, "pt-BR");

        // Unknown language falls back to first manual track
        let fallback = select_best_track(&tracks, &["ja"]).unwrap();
        assert!(!fallback.is_auto_generated);
    }

    #[test]
    fn parses_json3_transcript() {
        let segs = parse_transcript_payload(SAMPLE_JSON3).unwrap();
        assert_eq!(segs.len(), 2);
        assert!((segs[0].start_secs - 0.0).abs() < 1e-6);
        assert!((segs[0].duration_secs - 2.5).abs() < 1e-6);
        assert_eq!(segs[0].text, "Hello world");
        assert!((segs[1].start_secs - 5.5).abs() < 1e-6);
        assert!((segs[1].duration_secs - 4.2).abs() < 1e-6);
        assert_eq!(segs[1].text, "Rust & SQLite");
    }

    #[test]
    fn parses_xml_transcript() {
        let segs = parse_transcript_payload(SAMPLE_XML).unwrap();
        assert_eq!(segs.len(), 2);
        assert!((segs[0].start_secs - 0.0).abs() < 1e-6);
        assert!((segs[0].duration_secs - 3.5).abs() < 1e-6);
        assert_eq!(segs[0].text, "First line with &amp; entity");
        assert!((segs[1].start_secs - 3.5).abs() < 1e-6);
        assert!((segs[1].duration_secs - 2.25).abs() < 1e-6);
        assert_eq!(segs[1].text, "It's a \"test\" <ok>");
    }

    #[test]
    fn parses_srv3_xml_transcript() {
        let segs = parse_transcript_xml(SAMPLE_SRV3_XML).unwrap();
        assert_eq!(segs.len(), 2);
        assert!((segs[0].start_secs - 1.2).abs() < 1e-6);
        assert!((segs[0].duration_secs - 2.8).abs() < 1e-6);
        assert_eq!(segs[0].text, "Hello SRV3");
        assert!((segs[1].start_secs - 4.0).abs() < 1e-6);
        assert_eq!(segs[1].text, "Second segment");
    }

    #[test]
    fn rejects_unavailable_video_playability() {
        let player = serde_json::json!({
            "playabilityStatus": {
                "status": "LOGIN_REQUIRED",
                "reason": "Sign in to confirm you're not a bot"
            }
        });
        let err = check_playability(&player, "abc123def45").unwrap_err();
        assert!(err.to_string().contains("LOGIN_REQUIRED"));
    }

    #[test]
    fn rejects_unrecognized_payload_and_clamps_bad_xml_timestamps() {
        assert!(parse_transcript_payload("not json or xml").is_err());
        let xml = r#"<transcript><text start="-5" dur="NaN">Hello</text></transcript>"#;
        let segs = parse_transcript_xml(xml).unwrap();
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start_secs, 0.0);
        assert_eq!(segs[0].duration_secs, 0.0);
    }
}
