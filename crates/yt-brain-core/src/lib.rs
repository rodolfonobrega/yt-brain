pub mod agents;
pub mod client;
pub mod config;
pub mod discovery;
pub mod error;
pub mod redact;

pub use agents::{
    build_agent_command, detect_local_agents, find_agent, list_agent_models,
    parse_agent_json_output, parse_agy_models, parse_opencode_models, parse_pi_models,
    run_local_agent, run_local_agent_stateless, run_local_agent_with_model,
    run_local_agent_with_options, supported_effort_levels, AgentInvocation, AgentModelEntry,
    AgentRunResult, DetectedAgent,
};
pub use client::{
    chat_completion, chat_completion_text, chat_completion_with_options, create_embeddings,
    extract_api_error_message, parse_chat_completion_response, parse_embeddings_response,
    ChatMessage, ChatRequest, ChatResponse, TokenUsage,
};
pub use config::{
    AgentKind, AgentSessionMode, AppConfig, ModelEntry, ProviderConfig, ProviderPreset,
};
pub use discovery::{
    discover_models, parse_anthropic_models, parse_gemini_models, parse_ollama_models,
    parse_openai_models, parse_openrouter_models, parse_typesafe_models,
};
pub use error::CoreError;
pub use redact::{is_local_url, normalize_base_url, redact_error, redact_secret};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn app_config_starts_empty_without_ghost_providers() {
        let cfg = AppConfig::default();
        assert!(cfg.providers.is_empty());
        assert!(cfg.default_agent_session_mode.is_stateless());
        assert_eq!(cfg.default_agent_session_mode, AgentSessionMode::default());
    }

    #[test]
    fn local_url_detection() {
        assert!(is_local_url("http://localhost:11434/v1"));
        assert!(is_local_url("http://127.0.0.1:8080/v1"));
        assert!(is_local_url("http://[::1]:11434/v1"));
        assert!(is_local_url("http://::1/v1"));
        assert!(is_local_url("https://LOCALHOST/v1"));
        assert!(!is_local_url("https://api.openai.com/v1"));
        assert!(!is_local_url("https://openrouter.ai/api/v1"));
        assert!(!is_local_url("https://localhost.example.com/v1"));
        assert!(!is_local_url(""));
    }

    #[test]
    fn non_local_provider_requires_api_key() {
        let err = ProviderConfig::new(
            "openai",
            "OpenAI",
            ProviderPreset::OpenAi,
            "",
            None,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::MissingApiKey { .. }));

        let err2 = ProviderConfig::new(
            "or",
            "OpenRouter",
            ProviderPreset::OpenRouter,
            "https://openrouter.ai/api/v1",
            Some("   ".to_string()),
        )
        .unwrap_err();
        assert!(matches!(err2, CoreError::MissingApiKey { .. }));

        // Localhost may omit api_key
        let local = ProviderConfig::new(
            "ollama",
            "Ollama",
            ProviderPreset::Ollama,
            "http://localhost:11434/v1",
            None,
        )
        .unwrap();
        assert!(local.is_local());
        assert!(local.effective_api_key().is_none());

        let local_v4 = ProviderConfig::new(
            "local-v4",
            "Local",
            ProviderPreset::Custom,
            "http://127.0.0.1:8000/v1",
            None,
        )
        .unwrap();
        assert!(local_v4.is_local());

        let local_v6 = ProviderConfig::new(
            "local-v6",
            "Local v6",
            ProviderPreset::Custom,
            "http://[::1]:8000/v1",
            None,
        )
        .unwrap();
        assert!(local_v6.is_local());
    }

    #[test]
    fn redact_secret_removes_keys() {
        let msg = "request failed with Bearer sk-secret-123456 on server";
        let redacted = redact_secret(msg, Some("sk-secret-123456"));
        assert!(!redacted.contains("sk-secret-123456"));
        assert!(redacted.contains("[REDACTED]"));
    }

    #[test]
    fn parse_openrouter_accepts_tilde_aliases() {
        let body = r#"{
            "data": [
                { "id": "~openrouter/auto", "name": "Auto", "context_length": 128000 },
                { "id": "openai/gpt-4o-mini", "owned_by": "openai" }
            ]
        }"#;
        let models = parse_openrouter_models(body, ProviderPreset::OpenRouter).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "~openrouter/auto");
        assert_eq!(models[0].context_length, Some(128000));
        assert_eq!(models[1].id, "openai/gpt-4o-mini");
    }

    #[test]
    fn parse_typesafe_filters_and_strips_prefix() {
        let body = r#"{
            "data": [
                { "id": "~typesafe/judge-v1", "name": "Judge V1" },
                { "id": "typesafe/router-v2", "name": "Router V2" },
                { "id": "openai/gpt-4o", "name": "Not TypeSafe" },
                { "id": "typesafe/", "name": "Empty after strip" }
            ]
        }"#;
        let models = parse_typesafe_models(body).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "judge-v1");
        assert_eq!(models[0].raw_id.as_deref(), Some("~typesafe/judge-v1"));
        assert_eq!(models[0].provider, ProviderPreset::TypeSafe);
        assert_eq!(models[1].id, "router-v2");
        assert_eq!(models[1].raw_id.as_deref(), Some("typesafe/router-v2"));
    }

    #[test]
    fn parse_gemini_native_requires_generate_content_and_strips_prefix() {
        let body = r#"{
            "models": [
                {
                    "name": "models/gemini-2.5-flash",
                    "displayName": "Gemini 2.5 Flash",
                    "inputTokenLimit": 1048576,
                    "supportedGenerationMethods": ["generateContent", "countTokens"]
                },
                {
                    "name": "models/text-embedding-004",
                    "displayName": "Embedding",
                    "supportedGenerationMethods": ["embedContent"]
                }
            ]
        }"#;
        let models = parse_gemini_models(body).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "gemini-2.5-flash");
        assert_eq!(models[0].raw_id.as_deref(), Some("models/gemini-2.5-flash"));
        assert_eq!(models[0].context_length, Some(1048576));
    }

    #[test]
    fn parse_gemini_openai_compat_shape() {
        let body = r#"{
            "data": [
                { "id": "models/gemini-2.5-pro" },
                { "id": "gemini-2.5-flash" }
            ]
        }"#;
        let models = parse_gemini_models(body).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gemini-2.5-pro");
        assert_eq!(models[0].raw_id.as_deref(), Some("models/gemini-2.5-pro"));
        assert_eq!(models[1].id, "gemini-2.5-flash");
    }

    #[test]
    fn parse_anthropic_and_ollama_models() {
        let anthropic_body = r#"{
            "data": [
                { "id": "claude-sonnet-4-20250514", "display_name": "Claude Sonnet 4" }
            ]
        }"#;
        let a = parse_anthropic_models(anthropic_body).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].id, "claude-sonnet-4-20250514");
        assert_eq!(a[0].name.as_deref(), Some("Claude Sonnet 4"));

        let ollama_body = r#"{
            "models": [
                { "name": "llama3.2:latest", "model": "llama3.2:latest" }
            ]
        }"#;
        let o = parse_ollama_models(ollama_body).unwrap();
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].id, "llama3.2:latest");
    }

    #[test]
    fn parse_chat_completion_response_extracts_content_and_usage() {
        let body = r#"{
            "model": "gpt-test",
            "choices": [{ "message": { "role": "assistant", "content": "Hello cited [abc @ 01:23]" } }],
            "usage": { "prompt_tokens": 10, "completion_tokens": 6, "total_tokens": 16 }
        }"#;
        let resp = parse_chat_completion_response(body).unwrap();
        assert_eq!(resp.content, "Hello cited [abc @ 01:23]");
        assert_eq!(resp.model.as_deref(), Some("gpt-test"));
        assert_eq!(resp.usage.unwrap().total_tokens, Some(16));
    }

    #[test]
    fn agent_command_builder_uses_stateless_and_project_flags() {
        let claude_stateless = build_agent_command(
            AgentKind::Claude,
            Path::new("/usr/bin/claude"),
            "hi",
            &AgentSessionMode::Stateless,
        );
        assert!(claude_stateless.args.contains(&"--no-session-persistence".to_string()));

        let claude_project = build_agent_command(
            AgentKind::Claude,
            Path::new("/usr/bin/claude"),
            "hi",
            &AgentSessionMode::project(Some("sess-1".to_string())),
        );
        assert!(claude_project.args.contains(&"--resume".to_string()));
        assert!(claude_project.args.contains(&"sess-1".to_string()));

        let codex_stateless = build_agent_command(
            AgentKind::Codex,
            Path::new("/usr/bin/codex"),
            "hi",
            &AgentSessionMode::Stateless,
        );
        assert!(codex_stateless.args.contains(&"--ephemeral".to_string()));

        let pi_stateless = build_agent_command(
            AgentKind::Pi,
            Path::new("/usr/bin/pi"),
            "hi",
            &AgentSessionMode::Stateless,
        );
        assert!(pi_stateless.args.contains(&"--no-session".to_string()));

        let agy_project = build_agent_command(
            AgentKind::Antigravity,
            Path::new("/usr/bin/agy"),
            "hi",
            &AgentSessionMode::project(Some("conv-9".to_string())),
        );
        assert!(agy_project.args.contains(&"--conversation".to_string()));
    }

    #[test]
    fn preset_and_session_mode_parsing() {
        assert_eq!("openrouter".parse::<ProviderPreset>().unwrap(), ProviderPreset::OpenRouter);
        assert_eq!("type-safe".parse::<ProviderPreset>().unwrap(), ProviderPreset::TypeSafe);
        assert_eq!("agy".parse::<AgentKind>().unwrap(), AgentKind::Antigravity);
        assert_eq!("stateless".parse::<AgentSessionMode>().unwrap(), AgentSessionMode::Stateless);
        assert_eq!(
            "project:proj-123".parse::<AgentSessionMode>().unwrap(),
            AgentSessionMode::Project {
                session_id: Some("proj-123".to_string())
            }
        );
    }

    #[test]
    fn config_add_and_remove_provider() {
        let mut cfg = AppConfig::default();
        let p = ProviderConfig::new(
            "local-ollama",
            "Ollama",
            ProviderPreset::Ollama,
            "http://localhost:11434/v1",
            None,
        )
        .unwrap();
        cfg.add_provider(p).unwrap();
        cfg.default_provider = Some("local-ollama".to_string());
        assert_eq!(cfg.providers.len(), 1);
        assert!(cfg.get_provider("local-ollama").is_some());
        assert!(cfg.remove_provider("local-ollama"));
        assert!(cfg.providers.is_empty());
        assert!(cfg.default_provider.is_none());
    }

    #[test]
    fn parses_live_local_agent_models_and_json_session() {
        let agy_out = "Fetching available models...\ngemini-4-neon-high\tGemini Neon (High)\nclaude-sonnet-5-5-medium\tClaude Sonnet 5.5 (Medium)\n";
        let agy = parse_agy_models(agy_out);
        assert_eq!(agy.len(), 2);
        assert_eq!(agy[0].id, "gemini-4-neon-high");
        assert_eq!(agy[0].label.as_deref(), Some("Gemini Neon (High)"));

        let oc_out = "openai/gpt-5\nanthropic/claude-sonnet-4-6\n";
        let oc = parse_opencode_models(oc_out);
        assert_eq!(oc.len(), 2);
        assert_eq!(oc[1].id, "anthropic/claude-sonnet-4-6");

        let pi_out = "provider  model  context  max-out\nexplabs   deepseek-v4.1-flash  1.0M  393K\n";
        let pi = parse_pi_models(pi_out);
        assert_eq!(pi.len(), 1);
        assert_eq!(pi[0].id, "explabs/deepseek-v4.1-flash");

        let agy_json = r#"{"conversation_id":"conv-abc","status":"SUCCESS","response":"Hello world\n"}"#;
        let parsed = parse_agent_json_output(AgentKind::Antigravity, agy_json).unwrap();
        assert_eq!(parsed.session_id.as_deref(), Some("conv-abc"));
        assert_eq!(parsed.text, "Hello world");
    }
}
