/// Check whether a URL points to a local loopback host (`localhost`, `127.0.0.1`, `::1`).
pub fn is_local_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }

    let without_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);

    // Strip path, query, and fragment
    let authority = without_scheme
        .split(&['/', '?', '#'][..])
        .next()
        .unwrap_or("");

    // Strip optional userinfo (`user:pass@host`)
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);

    let host = if let Some(rest) = host_port.strip_prefix('[') {
        // Bracketed IPv6 literal, e.g. `[::1]:11434`
        rest.split_once(']').map(|(h, _)| h).unwrap_or(rest)
    } else if host_port.matches(':').count() == 1 {
        // `host:port`
        host_port.split_once(':').map(|(h, _)| h).unwrap_or(host_port)
    } else {
        // Bare IPv6 like `::1` or hostname without port
        host_port
    };

    matches!(host.to_ascii_lowercase().as_str(), "localhost" | "127.0.0.1" | "::1")
}

/// Trim whitespace and trailing slashes from a base URL.
pub fn normalize_base_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

/// Redact any occurrence of `secret` in `text`.
pub fn redact_secret(text: &str, secret: Option<&str>) -> String {
    let Some(raw) = secret else {
        return text.to_string();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return text.to_string();
    }
    text.replace(trimmed, "[REDACTED]")
}

/// Convert an error into a redacted string with any secret removed.
pub fn redact_error(err: impl std::fmt::Display, secret: Option<&str>) -> String {
    redact_secret(&err.to_string(), secret)
}
