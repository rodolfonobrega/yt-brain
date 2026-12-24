use crate::YouTubeError;
use serde_json::Value;

/// Percent-encode a string for use in URL query parameters (RFC 3986 unreserved chars).
pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(hex_upper(byte >> 4));
                out.push(hex_upper(byte & 0x0f));
            }
        }
    }
    out
}

fn hex_upper(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'A' + (n - 10)) as char,
        _ => unreachable!(),
    }
}

/// Extract a JSON object assigned to one of the given JS variable markers in HTML.
pub fn extract_json_object(html: &str, markers: &[&str]) -> Result<Value, YouTubeError> {
    for marker in markers {
        let mut search_from = 0;
        while let Some(pos) = html[search_from..].find(marker) {
            let abs = search_from + pos + marker.len();
            let tail = html[abs..].trim_start();
            if tail.starts_with('{') {
                if let Some(json_slice) = slice_balanced_object(tail) {
                    if let Ok(val) = serde_json::from_str::<Value>(json_slice) {
                        return Ok(val);
                    }
                }
            }
            search_from = abs;
        }
    }
    Err(YouTubeError::Parse(format!(
        "could not locate JSON object for markers: {}",
        markers.join(", ")
    )))
}

/// Given a string starting with `{`, return the slice up to and including its matching `}`.
/// Properly ignores braces inside JSON string literals and handles backslash escapes.
pub fn slice_balanced_object(input: &str) -> Option<&str> {
    if !input.starts_with('{') {
        return None;
    }
    let mut depth: usize = 0;
    let mut in_string = false;
    let mut escaped = false;

    for (idx, ch) in input.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&input[..=idx]);
                }
            }
            _ => {}
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_query_strings() {
        assert_eq!(url_encode("rust async tokio"), "rust+async+tokio");
        assert_eq!(url_encode("c++ & rust/2025"), "c%2B%2B+%26+rust%2F2025");
    }

    #[test]
    fn slices_balanced_json_with_braces_in_strings() {
        let s = r#"{"title":"a {b} \"}c\"","nested":{"x":1}}; trailing();"#;
        let sliced = slice_balanced_object(s).unwrap();
        assert_eq!(sliced, r#"{"title":"a {b} \"}c\"","nested":{"x":1}}"#);
    }

    #[test]
    fn extracts_json_after_marker() {
        let html = r#"<script>var ytInitialData = {"hello":"world {ok}"};</script>"#;
        let val = extract_json_object(html, &["var ytInitialData ="]).unwrap();
        assert_eq!(val["hello"], "world {ok}");
    }
}
