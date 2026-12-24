use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::redact::{is_local_url, normalize_base_url};

/// Supported LLM provider presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderPreset {
    OpenAi,
    Gemini,
    Anthropic,
    OpenRouter,
    Groq,
    DeepSeek,
    TypeSafe,
    Ollama,
    Custom,
}

impl ProviderPreset {
    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::Groq => "https://api.groq.com/openai/v1",
            Self::DeepSeek => "https://api.deepseek.com/v1",
            Self::TypeSafe => "https://openrouter.ai/api/v1",
            Self::Ollama => "http://localhost:11434/v1",
            Self::Custom => "",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Gemini => "Gemini",
            Self::Anthropic => "Anthropic",
            Self::OpenRouter => "OpenRouter",
            Self::Groq => "Groq",
            Self::DeepSeek => "DeepSeek",
            Self::TypeSafe => "TypeSafe",
            Self::Ollama => "Ollama",
            Self::Custom => "Custom",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
            Self::Anthropic => "anthropic",
            Self::OpenRouter => "openrouter",
            Self::Groq => "groq",
            Self::DeepSeek => "deepseek",
            Self::TypeSafe => "typesafe",
            Self::Ollama => "ollama",
            Self::Custom => "custom",
        }
    }

    pub fn all() -> &'static [ProviderPreset] {
        &[
            Self::OpenAi,
            Self::Gemini,
            Self::Anthropic,
            Self::OpenRouter,
            Self::Groq,
            Self::DeepSeek,
            Self::TypeSafe,
            Self::Ollama,
            Self::Custom,
        ]
    }
}

impl fmt::Display for ProviderPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.slug())
    }
}

impl FromStr for ProviderPreset {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "openai" | "open-ai" | "open_ai" => Ok(Self::OpenAi),
            "gemini" | "google" => Ok(Self::Gemini),
            "anthropic" | "claude" => Ok(Self::Anthropic),
            "openrouter" | "open-router" | "open_router" => Ok(Self::OpenRouter),
            "groq" => Ok(Self::Groq),
            "deepseek" | "deep-seek" | "deep_seek" => Ok(Self::DeepSeek),
            "typesafe" | "type-safe" | "type_safe" => Ok(Self::TypeSafe),
            "ollama" => Ok(Self::Ollama),
            "custom" => Ok(Self::Custom),
            other => Err(format!("unknown provider preset: '{other}'")),
        }
    }
}

/// Configuration for a single LLM provider.
/// Implements a custom `Debug` that redacts `api_key`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub preset: ProviderPreset,
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

impl fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("preset", &self.preset)
            .field("base_url", &self.base_url)
            .field("api_key", &self.effective_api_key().map(|_| "[redacted]"))
            .finish()
    }
}

impl ProviderConfig {
    /// Construct and validate a new `ProviderConfig`.
    /// Non-local URLs must supply a non-empty API key.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        preset: ProviderPreset,
        base_url: impl Into<String>,
        api_key: Option<String>,
    ) -> Result<Self, CoreError> {
        let base_url_raw = base_url.into();
        let resolved_url = if base_url_raw.trim().is_empty() {
            preset.default_base_url().to_string()
        } else {
            normalize_base_url(&base_url_raw)
        };
        let normalized_key = api_key
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty());

        let cfg = Self {
            id: id.into(),
            name: name.into(),
            preset,
            base_url: resolved_url,
            api_key: normalized_key,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// Return the trimmed API key if present and non-empty.
    pub fn effective_api_key(&self) -> Option<&str> {
        self.api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
    }

    /// Returns true if `base_url` points to `localhost`, `127.0.0.1`, or `::1`.
    pub fn is_local(&self) -> bool {
        is_local_url(&self.base_url)
    }

    /// Validate that `base_url` is non-empty and non-local hosts have an API key.
    pub fn validate(&self) -> Result<(), CoreError> {
        let url = self.base_url.trim();
        if url.is_empty() {
            return Err(CoreError::InvalidBaseUrl {
                provider: self.id.clone(),
                reason: "base_url cannot be empty".to_string(),
            });
        }
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(CoreError::InvalidBaseUrl {
                provider: self.id.clone(),
                reason: "base_url must start with http:// or https://".to_string(),
            });
        }
        if !self.is_local() && !url.starts_with("https://") {
            return Err(CoreError::InvalidBaseUrl {
                provider: self.id.clone(),
                reason: "remote providers must use https:// (http:// is only allowed for localhost/127.0.0.1/::1)".to_string(),
            });
        }
        if !self.is_local() && self.effective_api_key().is_none() {
            return Err(CoreError::MissingApiKey {
                provider: self.id.clone(),
                base_url: url.to_string(),
            });
        }
        Ok(())
    }
}

/// A model discovered live from a provider endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub provider: ProviderPreset,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_length: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_id: Option<String>,
}

/// Supported local coding-agent CLIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Claude,
    Codex,
    OpenCode,
    Antigravity,
    Pi,
}

impl AgentKind {
    pub fn binary_name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Antigravity => "agy",
            Self::Pi => "pi",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex CLI",
            Self::OpenCode => "OpenCode",
            Self::Antigravity => "Antigravity (agy)",
            Self::Pi => "Pi",
        }
    }

    pub fn all() -> &'static [AgentKind] {
        &[
            Self::Claude,
            Self::Codex,
            Self::OpenCode,
            Self::Antigravity,
            Self::Pi,
        ]
    }
}

impl fmt::Display for AgentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.binary_name())
    }
}

impl FromStr for AgentKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" => Ok(Self::Claude),
            "codex" => Ok(Self::Codex),
            "opencode" | "open-code" => Ok(Self::OpenCode),
            "antigravity" | "agy" => Ok(Self::Antigravity),
            "pi" => Ok(Self::Pi),
            other => Err(format!("unknown agent kind: '{other}'")),
        }
    }
}

/// Session persistence mode for local coding-agent calls.
/// Defaults to `Stateless` (fresh ephemeral call, zero persistent agent history).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AgentSessionMode {
    #[default]
    Stateless,
    Project {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
}

impl AgentSessionMode {
    pub fn stateless() -> Self {
        Self::Stateless
    }

    pub fn project(session_id: Option<String>) -> Self {
        Self::Project {
            session_id: session_id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        }
    }

    pub fn is_stateless(&self) -> bool {
        matches!(self, Self::Stateless)
    }
}

impl fmt::Display for AgentSessionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stateless => f.write_str("stateless"),
            Self::Project {
                session_id: Some(id),
            } => write!(f, "project:{id}"),
            Self::Project { session_id: None } => f.write_str("project"),
        }
    }
}

impl FromStr for AgentSessionMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("stateless") {
            return Ok(Self::Stateless);
        }
        if trimmed.eq_ignore_ascii_case("project") {
            return Ok(Self::Project { session_id: None });
        }
        if let Some((prefix, id)) = trimmed.split_once(':') {
            if prefix.eq_ignore_ascii_case("project") {
                return Ok(Self::project(Some(id.to_string())));
            }
        }
        Err(format!(
            "invalid agent session mode: '{trimmed}' (expected 'stateless', 'project', or 'project:<id>')"
        ))
    }
}

/// Top-level application configuration.
/// Starts with `providers: vec![]` — zero empty-key ghost providers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<AgentKind>,
    #[serde(default)]
    pub default_agent_session_mode: AgentSessionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding_model: Option<String>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub agent_models: std::collections::HashMap<String, String>,
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub agent_efforts: std::collections::HashMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            default_provider: None,
            default_model: None,
            default_agent: None,
            default_agent_session_mode: AgentSessionMode::Stateless,
            embedding_provider: None,
            embedding_model: None,
            agent_models: std::collections::HashMap::new(),
            agent_efforts: std::collections::HashMap::new(),
        }
    }
}

impl AppConfig {
    pub fn default_config_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("yt-brain").join("config.json"))
    }

    /// Load configuration from `path`. Returns `AppConfig::default()` if the file does not exist.
    /// Drops any invalid/empty-key remote ghost providers on load.
    pub fn load(path: &Path) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        let mut cfg: Self = serde_json::from_str(&raw)?;
        cfg.providers.retain(|p| p.validate().is_ok());
        if let Some(ref def) = cfg.default_provider {
            if !cfg.providers.iter().any(|p| &p.id == def) {
                cfg.default_provider = None;
            }
        }
        Ok(cfg)
    }

    /// Save configuration to `path`, creating parent directories as needed.
    /// On Unix, creates the file directly with mode `0600` and propagates permission errors.
    pub fn save(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;

        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .mode(0o600)
                .open(path)?;
            file.write_all(json.as_bytes())?;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(not(unix))]
        {
            std::fs::write(path, json)?;
        }
        Ok(())
    }

    /// Validate and add (or replace by `id`) a provider configuration.
    pub fn add_provider(&mut self, provider: ProviderConfig) -> Result<(), CoreError> {
        provider.validate()?;
        if let Some(existing) = self.providers.iter_mut().find(|p| p.id == provider.id) {
            *existing = provider;
        } else {
            self.providers.push(provider);
        }
        Ok(())
    }

    /// Remove a provider by `id`. Returns `true` if a provider was removed.
    pub fn remove_provider(&mut self, id: &str) -> bool {
        let before = self.providers.len();
        self.providers.retain(|p| p.id != id);
        if self.default_provider.as_deref() == Some(id) {
            self.default_provider = None;
        }
        self.providers.len() < before
    }

    /// Find a provider by `id`.
    pub fn get_provider(&self, id: &str) -> Option<&ProviderConfig> {
        self.providers.iter().find(|p| p.id == id)
    }
}
