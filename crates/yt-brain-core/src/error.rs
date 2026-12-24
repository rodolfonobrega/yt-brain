use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("missing API key for non-local provider '{provider}' ({base_url})")]
    MissingApiKey { provider: String, base_url: String },

    #[error("invalid base URL for provider '{provider}': {reason}")]
    InvalidBaseUrl { provider: String, reason: String },

    #[error("provider not found: {0}")]
    ProviderNotFound(String),

    #[error("HTTP request failed: {0}")]
    Http(String),

    #[error("failed to parse response: {0}")]
    Parse(String),

    #[error("API error (status {status}): {message}")]
    Api { status: u16, message: String },

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("local agent '{0}' not found in PATH")]
    AgentNotFound(String),

    #[error("local agent '{agent}' failed (exit {code:?}): {stderr}")]
    AgentFailed {
        agent: String,
        code: Option<i32>,
        stderr: String,
    },
}
