use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::ProviderConfig;
use crate::error::CoreError;
use crate::redact::{normalize_base_url, redact_error, redact_secret};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatResponse {
    pub content: String,
    pub model: Option<String>,
    pub usage: Option<TokenUsage>,
}

pub(crate) fn build_agent(timeout_secs: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .http_status_as_error(false)
        .max_redirects(0)
        .build();
    config.into()
}

/// Call `POST {base_url}/chat/completions` using OpenAI-compatible format.
/// Sends `Authorization: Bearer <key>` by default for all providers,
/// omitting the auth header for local hosts when no key is configured.
pub fn chat_completion(
    provider: &ProviderConfig,
    model: &str,
    messages: &[ChatMessage],
) -> Result<ChatResponse, CoreError> {
    let req = ChatRequest {
        model: model.to_string(),
        messages: messages.to_vec(),
        temperature: None,
        max_tokens: None,
    };
    chat_completion_with_options(provider, &req)
}

/// Call `POST {base_url}/chat/completions` with full request options.
pub fn chat_completion_with_options(
    provider: &ProviderConfig,
    request: &ChatRequest,
) -> Result<ChatResponse, CoreError> {
    provider.validate()?;
    let secret = provider.effective_api_key();
    let url = format!("{}/chat/completions", normalize_base_url(&provider.base_url));
    let agent = build_agent(120);

    let mut req_builder = agent
        .post(&url)
        .header("content-type", "application/json")
        .header("accept", "application/json");

    if let Some(key) = secret {
        req_builder = req_builder.header("authorization", &format!("Bearer {key}"));
    }

    let mut response = req_builder
        .send_json(request)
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

    parse_chat_completion_response(&body).map_err(|e| match e {
        CoreError::Parse(msg) => CoreError::Parse(redact_secret(&msg, secret)),
        other => other,
    })
}

/// Convenience helper for a single prompt (with optional system prompt).
pub fn chat_completion_text(
    provider: &ProviderConfig,
    model: &str,
    system: Option<&str>,
    prompt: &str,
) -> Result<String, CoreError> {
    let mut messages = Vec::with_capacity(2);
    if let Some(sys) = system {
        messages.push(ChatMessage::system(sys));
    }
    messages.push(ChatMessage::user(prompt));
    Ok(chat_completion(provider, model, &messages)?.content)
}

pub fn extract_api_error_message(body: &str) -> String {
    if let Ok(val) = serde_json::from_str::<Value>(body) {
        if let Some(msg) = val
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
        {
            return msg.to_string();
        }
        if let Some(msg) = val.get("error").and_then(Value::as_str) {
            return msg.to_string();
        }
        if let Some(msg) = val.get("message").and_then(Value::as_str) {
            return msg.to_string();
        }
    }
    body.chars().take(400).collect()
}

pub fn parse_chat_completion_response(body: &str) -> Result<ChatResponse, CoreError> {
    let val: Value = serde_json::from_str(body)
        .map_err(|e| CoreError::Parse(format!("invalid JSON in chat response: {e}")))?;

    let content = val
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|choice| choice.get("message"))
        .and_then(|msg| msg.get("content"))
        .and_then(|c| match c {
            Value::String(s) => Some(s.clone()),
            Value::Array(parts) => {
                let joined: String = parts
                    .iter()
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect();
                if joined.is_empty() {
                    None
                } else {
                    Some(joined)
                }
            }
            _ => None,
        })
        .ok_or_else(|| {
            CoreError::Parse("missing choices[0].message.content in chat response".to_string())
        })?;

    let model = val.get("model").and_then(Value::as_str).map(String::from);
    let usage = val.get("usage").map(|u| TokenUsage {
        prompt_tokens: u.get("prompt_tokens").and_then(Value::as_u64),
        completion_tokens: u.get("completion_tokens").and_then(Value::as_u64),
        total_tokens: u.get("total_tokens").and_then(Value::as_u64),
    });

    Ok(ChatResponse {
        content,
        model,
        usage,
    })
}

/// Calls an OpenAI-compatible `POST {base_url}/embeddings` endpoint for a batch of texts.
/// Works with OpenAI, OpenRouter, Gemini OpenAI-compat, Ollama, and custom servers.
pub fn create_embeddings(
    provider: &ProviderConfig,
    model: &str,
    inputs: &[String],
) -> Result<Vec<Vec<f32>>, CoreError> {
    if inputs.is_empty() {
        return Ok(Vec::new());
    }
    if model.trim().is_empty() {
        return Err(CoreError::Parse(
            "embedding model cannot be empty".to_string(),
        ));
    }
    let secret = provider.effective_api_key();
    let base = normalize_base_url(&provider.base_url);
    let url = format!("{base}/embeddings");

    let mut req = ureq::post(&url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json");
    if let Some(key) = secret {
        req = req.header("Authorization", &format!("Bearer {key}"));
    }

    let payload = serde_json::json!({
        "model": model.trim(),
        "input": inputs,
    });
    let payload_str = serde_json::to_string(&payload)
        .map_err(|e| CoreError::Parse(format!("failed to serialize embeddings request: {e}")))?;

    let mut response = req
        .config()
        .http_status_as_error(false)
        .build()
        .send(payload_str)
        .map_err(|e| CoreError::Http(redact_secret(&e.to_string(), secret)))?;

    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| CoreError::Http(redact_secret(&e.to_string(), secret)))?;

    if !(200..300).contains(&status) {
        return Err(CoreError::Api {
            status,
            message: redact_secret(&extract_api_error_message(&body), secret),
        });
    }

    parse_embeddings_response(&body).map_err(|e| match e {
        CoreError::Parse(msg) => CoreError::Parse(redact_secret(&msg, secret)),
        other => other,
    })
}

pub fn parse_embeddings_response(body: &str) -> Result<Vec<Vec<f32>>, CoreError> {
    let val: Value = serde_json::from_str(body)
        .map_err(|e| CoreError::Parse(format!("invalid JSON in embeddings response: {e}")))?;
    let data = val
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Parse("missing data[] in embeddings response".to_string()))?;

    let mut indexed: Vec<(usize, Vec<f32>)> = Vec::with_capacity(data.len());
    for (fallback_idx, item) in data.iter().enumerate() {
        let idx = item
            .get("index")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or(fallback_idx);
        let arr = item
            .get("embedding")
            .and_then(Value::as_array)
            .ok_or_else(|| CoreError::Parse("missing embedding[] vector".to_string()))?;
        let vec: Vec<f32> = arr
            .iter()
            .filter_map(|v| v.as_f64().map(|f| f as f32))
            .collect();
        if vec.is_empty() {
            return Err(CoreError::Parse("empty embedding vector returned".to_string()));
        }
        indexed.push((idx, vec));
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    Ok(indexed.into_iter().map(|(_, v)| v).collect())
}
