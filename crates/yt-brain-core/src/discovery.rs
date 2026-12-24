use std::collections::HashSet;

use regex_lite::Regex;
use serde_json::Value;

use crate::client::{build_agent, extract_api_error_message};
use crate::config::{ModelEntry, ProviderConfig, ProviderPreset};
use crate::error::CoreError;
use crate::redact::{normalize_base_url, redact_error, redact_secret};

const OPENROUTER_MODELS_URL: &str = "https://openrouter.ai/api/v1/models";
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Discover live models from a provider's API. Never uses hardcoded chat model lists.
pub fn discover_models(provider: &ProviderConfig) -> Result<Vec<ModelEntry>, CoreError> {
    let secret = provider.effective_api_key();

    match provider.preset {
        ProviderPreset::TypeSafe => discover_typesafe_models(provider),
        ProviderPreset::OpenRouter => discover_openrouter_models(provider),
        ProviderPreset::Gemini => discover_gemini_models(provider),
        ProviderPreset::Anthropic => {
            provider.validate()?;
            let url = format!("{}/models?limit=100", normalize_base_url(&provider.base_url));
            let mut headers = vec![("anthropic-version", ANTHROPIC_VERSION.to_string())];
            if let Some(key) = secret {
                headers.push(("x-api-key", key.to_string()));
            }
            let body = http_get(&url, &headers, secret)?;
            parse_anthropic_models(&body)
                .map_err(|e| redact_core_error(e, secret))
        }
        ProviderPreset::Ollama => {
            provider.validate()?;
            let root = ollama_root_url(&provider.base_url);
            let url = format!("{root}/api/tags");
            let headers = bearer_headers(secret);
            let body = http_get(&url, &headers, secret)?;
            parse_ollama_models(&body).map_err(|e| redact_core_error(e, secret))
        }
        ProviderPreset::OpenAi
        | ProviderPreset::Groq
        | ProviderPreset::DeepSeek
        | ProviderPreset::Custom => {
            provider.validate()?;
            let url = format!("{}/models", normalize_base_url(&provider.base_url));
            let headers = bearer_headers(secret);
            let body = http_get(&url, &headers, secret)?;
            parse_openai_models(&body, provider.preset)
                .map_err(|e| redact_core_error(e, secret))
        }
    }
}

fn discover_openrouter_models(provider: &ProviderConfig) -> Result<Vec<ModelEntry>, CoreError> {
    let secret = provider.effective_api_key();
    let base = normalize_base_url(&provider.base_url);
    let headers = bearer_headers(secret);

    let mut seen = HashSet::new();
    let mut results = Vec::new();

    for modality in ["text", "decisions"] {
        let url = format!("{base}/models?output_modalities={modality}");
        let body = http_get(&url, &headers, secret)?;
        let entries = parse_openrouter_models(&body, ProviderPreset::OpenRouter)
            .map_err(|e| redact_core_error(e, secret))?;
        for entry in entries {
            if seen.insert(entry.id.clone()) {
                results.push(entry);
            }
        }
    }

    Ok(results)
}

/// TypeSafe models are discovered via OpenRouter's public `output_modalities=decisions` endpoint,
/// filtering `^~?typesafe/` and stripping the prefix.
fn discover_typesafe_models(provider: &ProviderConfig) -> Result<Vec<ModelEntry>, CoreError> {
    let secret = provider.effective_api_key();
    let base = normalize_base_url(&provider.base_url);
    let host_is_openrouter = base
        .strip_prefix("https://")
        .or_else(|| base.strip_prefix("http://"))
        .map(|rest| rest.split('/').next().unwrap_or(""))
        .map(|h| h.eq_ignore_ascii_case("openrouter.ai"))
        .unwrap_or(false);
    let (url, headers) = if base.is_empty() || host_is_openrouter || base == "https://api.typesafe.ai" {
        (format!("{OPENROUTER_MODELS_URL}?output_modalities=decisions"), Vec::new())
    } else {
        provider.validate()?;
        (format!("{base}/models?output_modalities=decisions"), bearer_headers(secret))
    };
    let body = http_get(&url, &headers, secret)?;
    parse_typesafe_models(&body).map_err(|e| redact_core_error(e, secret))
}

fn discover_gemini_models(provider: &ProviderConfig) -> Result<Vec<ModelEntry>, CoreError> {
    provider.validate()?;
    let secret = provider.effective_api_key();
    let base = normalize_base_url(&provider.base_url);
    let url = format!("{base}/models");

    let is_openai_compat = base.ends_with("/openai") || base.contains("/openai/");
    let headers = if is_openai_compat {
        bearer_headers(secret)
    } else if let Some(key) = secret {
        vec![("x-goog-api-key", key.to_string())]
    } else {
        Vec::new()
    };

    let body = http_get(&url, &headers, secret)?;
    parse_gemini_models(&body).map_err(|e| redact_core_error(e, secret))
}

fn bearer_headers(secret: Option<&str>) -> Vec<(&'static str, String)> {
    match secret {
        Some(key) => vec![("authorization", format!("Bearer {key}"))],
        None => Vec::new(),
    }
}

fn ollama_root_url(base_url: &str) -> String {
    let normalized = normalize_base_url(base_url);
    normalized
        .strip_suffix("/v1")
        .unwrap_or(&normalized)
        .trim_end_matches('/')
        .to_string()
}

fn http_get(
    url: &str,
    headers: &[(&str, String)],
    secret: Option<&str>,
) -> Result<String, CoreError> {
    let agent = build_agent(30);
    let mut req = agent.get(url).header("accept", "application/json");
    for (k, v) in headers {
        req = req.header(*k, v.as_str());
    }

    let mut response = req
        .call()
        .map_err(|e| CoreError::Http(redact_error(e, secret)))?;

    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| CoreError::Http(redact_error(e, secret)))?;

    if status >= 400 {
        return Err(CoreError::Api {
            status,
            message: redact_secret(&extract_api_error_message(&body), secret),
        });
    }

    Ok(body)
}

fn redact_core_error(err: CoreError, secret: Option<&str>) -> CoreError {
    match err {
        CoreError::Parse(msg) => CoreError::Parse(redact_secret(&msg, secret)),
        CoreError::Http(msg) => CoreError::Http(redact_secret(&msg, secret)),
        CoreError::Api { status, message } => CoreError::Api {
            status,
            message: redact_secret(&message, secret),
        },
        other => other,
    }
}

/// Parse OpenAI-compatible `{ "data": [ { "id": ..., ... } ] }` responses.
pub fn parse_openai_models(body: &str, preset: ProviderPreset) -> Result<Vec<ModelEntry>, CoreError> {
    let val: Value = serde_json::from_str(body)
        .map_err(|e| CoreError::Parse(format!("invalid models JSON: {e}")))?;
    let arr = val
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Parse("missing 'data' array in models response".to_string()))?;

    let mut models = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(id) = item.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        models.push(ModelEntry {
            id: id.to_string(),
            name: item.get("name").and_then(Value::as_str).map(String::from),
            provider: preset,
            owned_by: item
                .get("owned_by")
                .and_then(Value::as_str)
                .map(String::from),
            context_length: item
                .get("context_length")
                .and_then(Value::as_u64)
                .or_else(|| item.get("context_window").and_then(Value::as_u64)),
            raw_id: None,
        });
    }
    Ok(models)
}

/// Parse OpenRouter models, accepting leading `~` alias IDs.
pub fn parse_openrouter_models(
    body: &str,
    preset: ProviderPreset,
) -> Result<Vec<ModelEntry>, CoreError> {
    parse_openai_models(body, preset)
}

/// Parse OpenRouter `output_modalities=decisions` response for TypeSafe,
/// filtering `^~?typesafe/` and stripping the prefix.
pub fn parse_typesafe_models(body: &str) -> Result<Vec<ModelEntry>, CoreError> {
    let re = Regex::new(r"^~?typesafe/").expect("valid static regex");
    let entries = parse_openrouter_models(body, ProviderPreset::TypeSafe)?;

    let mut filtered = Vec::new();
    for entry in entries {
        if let Some(m) = re.find(&entry.id) {
            let stripped = entry.id[m.end()..].to_string();
            if stripped.is_empty() {
                continue;
            }
            filtered.push(ModelEntry {
                id: stripped,
                raw_id: Some(entry.id),
                name: entry.name,
                provider: ProviderPreset::TypeSafe,
                owned_by: entry.owned_by.or_else(|| Some("typesafe".to_string())),
                context_length: entry.context_length,
            });
        }
    }
    Ok(filtered)
}

/// Parse Gemini model responses:
/// - If native `{ "models": [...] }` shape is returned, require `generateContent`
///   in `supportedGenerationMethods` and strip leading `models/`.
/// - If OpenAI-compatible `{ "data": [...] }` shape is returned, strip leading `models/` if present.
pub fn parse_gemini_models(body: &str) -> Result<Vec<ModelEntry>, CoreError> {
    let val: Value = serde_json::from_str(body)
        .map_err(|e| CoreError::Parse(format!("invalid Gemini models JSON: {e}")))?;

    if let Some(arr) = val.get("models").and_then(Value::as_array) {
        let mut models = Vec::new();
        for item in arr {
            let supports_generate = item
                .get("supportedGenerationMethods")
                .and_then(Value::as_array)
                .map(|methods| {
                    methods
                        .iter()
                        .any(|m| m.as_str() == Some("generateContent"))
                })
                .unwrap_or(false);
            if !supports_generate {
                continue;
            }
            let Some(raw_name) = item
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let id = raw_name
                .strip_prefix("models/")
                .unwrap_or(raw_name)
                .to_string();
            models.push(ModelEntry {
                id,
                name: item
                    .get("displayName")
                    .and_then(Value::as_str)
                    .map(String::from),
                provider: ProviderPreset::Gemini,
                owned_by: Some("google".to_string()),
                context_length: item.get("inputTokenLimit").and_then(Value::as_u64),
                raw_id: if raw_name.starts_with("models/") {
                    Some(raw_name.to_string())
                } else {
                    None
                },
            });
        }
        return Ok(models);
    }

    let mut entries = parse_openai_models(body, ProviderPreset::Gemini)?;
    for entry in &mut entries {
        if let Some(stripped) = entry.id.strip_prefix("models/") {
            let raw = entry.id.clone();
            entry.id = stripped.to_string();
            entry.raw_id = Some(raw);
        }
    }
    Ok(entries)
}

/// Parse Anthropic `{ "data": [ { "id": ..., "display_name": ... } ] }` responses.
pub fn parse_anthropic_models(body: &str) -> Result<Vec<ModelEntry>, CoreError> {
    let val: Value = serde_json::from_str(body)
        .map_err(|e| CoreError::Parse(format!("invalid Anthropic models JSON: {e}")))?;
    let arr = val
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Parse("missing 'data' array in Anthropic response".to_string()))?;

    let mut models = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(id) = item.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        models.push(ModelEntry {
            id: id.to_string(),
            name: item
                .get("display_name")
                .and_then(Value::as_str)
                .map(String::from),
            provider: ProviderPreset::Anthropic,
            owned_by: Some("anthropic".to_string()),
            context_length: item.get("context_length").and_then(Value::as_u64),
            raw_id: None,
        });
    }
    Ok(models)
}

/// Parse Ollama `/api/tags` `{ "models": [ { "name": ..., "model": ... } ] }` responses.
pub fn parse_ollama_models(body: &str) -> Result<Vec<ModelEntry>, CoreError> {
    let val: Value = serde_json::from_str(body)
        .map_err(|e| CoreError::Parse(format!("invalid Ollama tags JSON: {e}")))?;
    let arr = val
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Parse("missing 'models' array in Ollama response".to_string()))?;

    let mut models = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(name) = item
            .get("name")
            .or_else(|| item.get("model"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        models.push(ModelEntry {
            id: name.to_string(),
            name: Some(name.to_string()),
            provider: ProviderPreset::Ollama,
            owned_by: Some("ollama".to_string()),
            context_length: None,
            raw_id: None,
        });
    }
    Ok(models)
}
