#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

fn config_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

use serde::{Deserialize, Serialize};
use yt_brain_core::{
    chat_completion_text, create_embeddings, detect_local_agents, discover_models,
    list_agent_models as core_list_agent_models, redact_error, run_local_agent_with_options,
    supported_effort_levels, AgentKind, AgentModelEntry, AgentRunResult, AgentSessionMode,
    AppConfig, ModelEntry, ProviderConfig, ProviderPreset,
};
use yt_brain_rag::{
    build_cited_rag_prompt, build_skill_export_prompt, chunk_segments, format_timestamp, rrf_fuse,
    ContextSnippet, RankHit, SegmentInput, DEFAULT_RRF_K,
};
use yt_brain_store::{
    ChatSession, NewChunk, NewTranscriptSegment, NewVideo, Project, Store, TranscriptSearchHit,
    Video,
};
use yt_brain_youtube::{
    extract_video_id, fetch_playlist_videos, fetch_transcript, search_videos, VideoResult,
};

fn db_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("yt-brain")
        .join("yt-brain.db")
}

fn cfg_path() -> PathBuf {
    AppConfig::default_config_path().unwrap_or_else(|| PathBuf::from("yt-brain-config.json"))
}

fn skill_dir_for(slug: &str) -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".agents")
        .join("skills")
        .join(slug)
}

fn open_store() -> Result<Store, String> {
    Store::open(&db_path()).map_err(|e| e.to_string())
}

fn load_config_strict() -> Result<AppConfig, String> {
    let path = cfg_path();
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    AppConfig::load(&path)
        .map_err(|e| format!("Could not read config at {}: {e}", path.display()))
}

fn load_config() -> AppConfig {
    load_config_strict().unwrap_or_default()
}

fn save_config(cfg: &AppConfig) -> Result<(), String> {
    cfg.save(&cfg_path()).map_err(|e| e.to_string())
}

fn url_origin(raw: &str) -> String {
    let s = raw.trim().to_ascii_lowercase();
    let Some((scheme, rest)) = s.split_once("://") else {
        return s;
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    format!("{scheme}://{authority}")
}

fn ensure_default_project(store: &Store) -> Result<Vec<Project>, String> {
    let mut projects = store.list_projects().map_err(|e| e.to_string())?;
    if projects.is_empty() {
        let created = store
            .create_project("Default", None)
            .map_err(|e| e.to_string())?;
        projects.push(created);
    }
    Ok(projects)
}

#[derive(Serialize)]
struct ProjectDto {
    id: String,
    name: String,
    description: Option<String>,
    video_count: usize,
}

#[derive(Serialize)]
struct PublicProvider {
    id: String,
    name: String,
    preset: String,
    base_url: String,
    is_local: bool,
    has_key: bool,
}

#[derive(Serialize)]
struct PublicAgent {
    id: String,
    name: String,
}

#[derive(Serialize)]
struct ChatTurnDto {
    role: String,
    content: String,
}

#[derive(Serialize)]
struct TranscriptLineDto {
    start_secs: f64,
    duration_secs: f64,
    text: String,
}

#[derive(Serialize)]
struct BootstrapPayload {
    projects: Vec<ProjectDto>,
    active_project_id: String,
    videos: Vec<Video>,
    chat_messages: Vec<ChatTurnDto>,
    providers: Vec<PublicProvider>,
    agents: Vec<PublicAgent>,
    default_provider: Option<String>,
    default_model: Option<String>,
    default_agent: Option<String>,
    remember_chat: bool,
    embedding_provider: Option<String>,
    embedding_model: Option<String>,
    agent_models: HashMap<String, String>,
    agent_efforts: HashMap<String, String>,
    chat_sessions: Vec<ChatSession>,
    data_dir: String,
}

#[derive(Serialize)]
struct Citation {
    video_id: String,
    title: String,
    start_secs: f64,
    label: String,
}

#[derive(Serialize)]
struct AnswerPayload {
    answer: String,
    citations: Vec<Citation>,
    reused_session: bool,
    session_id: Option<String>,
}

#[derive(Serialize)]
struct AddVideoPayload {
    video_id: String,
    title: String,
    chunk_count: usize,
}

#[derive(Serialize)]
struct ConnectResultDto {
    provider: PublicProvider,
    models: Vec<ModelEntry>,
}

#[derive(Serialize)]
struct SearchResultDto {
    id: String,
    title: String,
    channel: String,
    duration_secs: Option<u64>,
    duration_label: String,
    description: Option<String>,
    url: String,
    thumbnail_url: String,
}

#[derive(Deserialize)]
struct AddVideoInput {
    id: String,
    title: String,
    channel: String,
    duration_secs: Option<u64>,
    url: String,
}

fn map_provider(p: &ProviderConfig) -> PublicProvider {
    PublicProvider {
        id: p.id.clone(),
        name: p.name.clone(),
        preset: p.preset.slug().to_string(),
        base_url: p.base_url.clone(),
        is_local: p.is_local(),
        has_key: p.effective_api_key().is_some(),
    }
}

fn build_bootstrap(active_project_id: Option<String>) -> Result<BootstrapPayload, String> {
    let store = open_store()?;
    let raw_projects = ensure_default_project(&store)?;
    let counts = store.count_videos_by_project().unwrap_or_default();
    let projects: Vec<ProjectDto> = raw_projects
        .iter()
        .map(|p| ProjectDto {
            id: p.id.clone(),
            name: p.name.clone(),
            description: p.description.clone(),
            video_count: *counts.get(&p.id).unwrap_or(&0),
        })
        .collect();
    let chosen_id = active_project_id
        .filter(|id| projects.iter().any(|p| &p.id == id))
        .unwrap_or_else(|| projects[0].id.clone());
    let videos = store.list_videos(&chosen_id).map_err(|e| e.to_string())?;
    let cfg = load_config();
    let remember_chat = !cfg.default_agent_session_mode.is_stateless();
    let chat_sessions = if remember_chat {
        store.list_chat_sessions(&chosen_id).unwrap_or_default()
    } else {
        Vec::new()
    };
    let chat_messages = if remember_chat {
        if let Some(first_session) = chat_sessions.first() {
            store
                .list_session_messages(&first_session.id)
                .unwrap_or_default()
                .into_iter()
                .map(|m| ChatTurnDto {
                    role: m.role,
                    content: m.content,
                })
                .collect()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    let agents = detect_local_agents()
        .into_iter()
        .map(|a| PublicAgent {
            id: a.kind.binary_name().to_string(),
            name: a.kind.display_name().to_string(),
        })
        .collect();

    Ok(BootstrapPayload {
        projects,
        active_project_id: chosen_id,
        videos,
        chat_messages,
        providers: cfg.providers.iter().map(map_provider).collect(),
        agents,
        default_provider: cfg.default_provider,
        default_model: cfg.default_model,
        default_agent: cfg.default_agent.map(|a| a.binary_name().to_string()),
        remember_chat,
        embedding_provider: cfg.embedding_provider,
        embedding_model: cfg.embedding_model,
        agent_models: cfg.agent_models,
        agent_efforts: cfg.agent_efforts,
        chat_sessions,
        data_dir: db_path()
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
    })
}

#[tauri::command]
fn get_bootstrap(project_id: Option<String>) -> Result<BootstrapPayload, String> {
    build_bootstrap(project_id)
}

#[tauri::command]
fn create_project(name: String) -> Result<ProjectDto, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Enter a collection name.".to_string());
    }
    let store = open_store()?;
    let p = store
        .create_project(clean, None)
        .map_err(|e| e.to_string())?;
    Ok(ProjectDto {
        id: p.id,
        name: p.name,
        description: p.description,
        video_count: 0,
    })
}

#[tauri::command]
fn rename_project(id: String, name: String) -> Result<(), String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Collection name cannot be empty.".to_string());
    }
    let store = open_store()?;
    store.rename_project(&id, clean).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn delete_project(id: String) -> Result<(), String> {
    let store = open_store()?;
    store.delete_project(&id).map_err(|e| e.to_string())?;
    let _ = ensure_default_project(&store)?;
    Ok(())
}

#[tauri::command]
fn list_videos(project_id: String) -> Result<Vec<Video>, String> {
    let store = open_store()?;
    store.list_videos(&project_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_video(project_id: String, video_id: String) -> Result<(), String> {
    let store = open_store()?;
    store
        .delete_video(&project_id, &video_id)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn get_video_transcript(
    project_id: String,
    video_id: String,
) -> Result<Vec<TranscriptLineDto>, String> {
    let store = open_store()?;
    let segs = store
        .get_transcript_segments(&project_id, &video_id)
        .map_err(|e| e.to_string())?;
    Ok(segs
        .into_iter()
        .map(|s| TranscriptLineDto {
            start_secs: s.start_secs,
            duration_secs: s.duration_secs,
            text: s.text,
        })
        .collect())
}

#[tauri::command]
fn clear_chat_history(project_id: String, session_id: Option<String>) -> Result<(), String> {
    let store = open_store()?;
    if let Some(sid) = session_id.filter(|s| !s.trim().is_empty()) {
        store
            .clear_session_messages(&sid)
            .map_err(|e| e.to_string())?;
    } else {
        store
            .clear_chat_history(&project_id)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn fetch_oembed_meta(video_id: &str) -> (String, String) {
    let oembed_url = format!(
        "https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={video_id}&format=json"
    );
    if let Ok(mut resp) = ureq::get(&oembed_url).call() {
        if let Ok(val) = resp.body_mut().read_json::<serde_json::Value>() {
            let title = val
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("YouTube Video")
                .to_string();
            let author = val
                .get("author_name")
                .and_then(|v| v.as_str())
                .unwrap_or("YouTube")
                .to_string();
            return (title, author);
        }
    }
    (format!("YouTube video ({video_id})"), "YouTube".to_string())
}

#[tauri::command]
async fn search_youtube(query: String, limit: Option<usize>) -> Result<Vec<SearchResultDto>, String> {
    let q = query.trim().to_string();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let max_results = limit.unwrap_or(18).clamp(1, 50);
    tauri::async_runtime::spawn_blocking(move || {
        // Playlist URL support (e.g. youtube.com/playlist?list=...)
        if q.contains("youtube.com/playlist") && q.contains("list=") {
            let items: Vec<VideoResult> =
                fetch_playlist_videos(&q, max_results).map_err(|e| e.to_string())?;
            return Ok(items
                .into_iter()
                .map(|v| {
                    let dur = v
                        .duration_secs
                        .map(|s| {
                            let raw = format_timestamp(s as f64);
                            raw.strip_prefix('0')
                                .filter(|rest| !rest.starts_with(':'))
                                .unwrap_or(&raw)
                                .to_string()
                        })
                        .unwrap_or_default();
                    let thumb = format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", v.id);
                    SearchResultDto {
                        id: v.id,
                        title: v.title,
                        channel: v.channel,
                        duration_secs: v.duration_secs,
                        duration_label: dur,
                        description: v.description,
                        url: v.url,
                        thumbnail_url: thumb,
                    }
                })
                .collect());
        }

        // Direct YouTube URL lookup only (avoid misclassifying 11-letter words like "programming")
        let looks_like_url = q.contains("youtube.com/") || q.contains("youtu.be/");
        if looks_like_url {
            if let Ok(vid) = extract_video_id(&q) {
                let (title, channel) = fetch_oembed_meta(&vid);
                return Ok(vec![SearchResultDto {
                    id: vid.clone(),
                    title,
                    channel,
                    duration_secs: None,
                    duration_label: String::new(),
                    description: None,
                    url: format!("https://www.youtube.com/watch?v={vid}"),
                    thumbnail_url: format!("https://i.ytimg.com/vi/{vid}/mqdefault.jpg"),
                }]);
            }
        }

        let items: Vec<VideoResult> = search_videos(&q, max_results).map_err(|e| e.to_string())?;
        Ok(items
            .into_iter()
            .map(|v| {
                let dur = v
                    .duration_secs
                    .map(|s| {
                        let raw = format_timestamp(s as f64);
                        raw.strip_prefix('0').filter(|rest| !rest.starts_with(':')).unwrap_or(&raw).to_string()
                    })
                    .unwrap_or_default();
                let thumb = format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", v.id);
                SearchResultDto {
                    id: v.id,
                    title: v.title,
                    channel: v.channel,
                    duration_secs: v.duration_secs,
                    duration_label: dur,
                    description: v.description,
                    url: v.url,
                    thumbnail_url: thumb,
                }
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn add_video(
    project_id: String,
    video: AddVideoInput,
    langs: Vec<String>,
) -> Result<AddVideoPayload, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let vid = extract_video_id(&video.id).map_err(|e| e.to_string())?;
        let lang_refs: Vec<&str> = langs.iter().map(String::as_str).collect();
        let segments = fetch_transcript(&vid, &lang_refs).map_err(|e| e.to_string())?;
        let store = open_store()?;
        store
            .save_video(
                &project_id,
                &NewVideo {
                    video_id: vid.clone(),
                    title: video.title.clone(),
                    channel: Some(video.channel),
                    duration_secs: video.duration_secs.map(|d| d as i64),
                    url: video.url,
                },
            )
            .map_err(|e| e.to_string())?;
        let seg_rows: Vec<NewTranscriptSegment> = segments
            .iter()
            .map(|s| NewTranscriptSegment {
                start_secs: s.start_secs,
                duration_secs: s.duration_secs,
                text: s.text.clone(),
            })
            .collect();
        if let Err(e) = store.save_transcript_segments(&project_id, &vid, &seg_rows) {
            let _ = store.delete_video(&project_id, &vid);
            return Err(e.to_string());
        }
        let chunk_inputs: Vec<SegmentInput> = segments
            .iter()
            .map(|s| SegmentInput {
                start_secs: s.start_secs,
                duration_secs: s.duration_secs,
                text: s.text.clone(),
            })
            .collect();
        let chunks = chunk_segments(&chunk_inputs, &Default::default());
        let new_chunks: Vec<NewChunk> = chunks
            .iter()
            .map(|c| NewChunk {
                chunk_index: c.chunk_index,
                start_secs: c.start_secs,
                end_secs: c.end_secs,
                text: c.text.clone(),
            })
            .collect();
        let count = new_chunks.len();
        if let Err(e) = store.save_chunks(&project_id, &vid, &new_chunks) {
            let _ = store.delete_video(&project_id, &vid);
            return Err(e.to_string());
        }
        Ok(AddVideoPayload {
            video_id: vid,
            title: video.title,
            chunk_count: count,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

fn slugify(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Validates connectivity and loads live models BEFORE persisting the provider,
/// so invalid keys never create false-positive "Connected" entries.
#[tauri::command]
async fn connect_provider(
    preset: String,
    name: String,
    base_url: Option<String>,
    api_key: Option<String>,
    existing_id: Option<String>,
) -> Result<ConnectResultDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let preset_enum = preset.parse::<ProviderPreset>().map_err(|e| e.to_string())?;
        let display_name = if name.trim().is_empty() {
            preset_enum.display_name().to_string()
        } else {
            name.trim().to_string()
        };
        let (id, prov) = {
            let _guard = config_lock().lock().map_err(|_| "Config lock poisoned.".to_string())?;
            let cfg = load_config_strict()?;
            let id = match existing_id.filter(|s| !s.trim().is_empty()) {
                Some(eid) => eid,
                None => {
                    let base = {
                        let s = slugify(&display_name);
                        if s.is_empty() {
                            preset_enum.slug().to_string()
                        } else {
                            s
                        }
                    };
                    if preset_enum == ProviderPreset::Custom
                        && cfg.providers.iter().any(|p| p.id == base)
                    {
                        let mut n = 2usize;
                        loop {
                            let cand = format!("{base}-{n}");
                            if !cfg.providers.iter().any(|p| p.id == cand) {
                                break cand;
                            }
                            n += 1;
                        }
                    } else {
                        base
                    }
                }
            };

            let url = base_url
                .map(|u| u.trim().to_string())
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| preset_enum.default_base_url().to_string());

            let explicit_key = api_key
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty());

            let existing_prov = cfg.get_provider(&id);
            let existing_key = existing_prov
                .and_then(|p| p.effective_api_key().map(str::to_string));
            let origin_changed = existing_prov
                .is_some_and(|p| url_origin(&p.base_url) != url_origin(&url));

            if explicit_key.is_none() && origin_changed && existing_key.is_some() {
                return Err(
                    "Endpoint origin changed. Re-enter the API key for the new host.".to_string(),
                );
            }

            let resolved_key = explicit_key.or(existing_key);
            let prov = ProviderConfig::new(id.clone(), display_name, preset_enum, url, resolved_key)
                .map_err(|e| e.to_string())?;
            (id, prov)
        };

        // Test live connection and fetch models BEFORE saving
        let models = discover_models(&prov)
            .map_err(|e| redact_error(&e.to_string(), prov.effective_api_key()))?;

        // Re-lock and merge against latest config so concurrent preference edits are preserved
        {
            let _guard = config_lock().lock().map_err(|_| "Config lock poisoned.".to_string())?;
            let mut cfg = load_config_strict()?;
            let provider_changed = cfg.default_provider.as_deref() != Some(id.as_str());
            cfg.providers.retain(|p| p.id != id);
            cfg.providers.push(prov.clone());
            cfg.default_provider = Some(id);
            cfg.default_agent = None;
            if provider_changed
                || !cfg
                    .default_model
                    .as_deref()
                    .map(|dm| models.iter().any(|m| m.id == dm))
                    .unwrap_or(false)
            {
                cfg.default_model = models.first().map(|m| m.id.clone());
            }
            save_config(&cfg)?;
        }

        Ok(ConnectResultDto {
            provider: map_provider(&prov),
            models,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn remove_provider(id: String) -> Result<(), String> {
    let _guard = config_lock().lock().map_err(|_| "Config lock poisoned.".to_string())?;
    let mut cfg = load_config_strict()?;
    let was_default = cfg.default_provider.as_deref() == Some(id.as_str());
    cfg.remove_provider(&id);
    if was_default {
        cfg.default_model = None;
    }
    save_config(&cfg)
}

#[tauri::command]
async fn load_provider_models(provider_id: String) -> Result<Vec<ModelEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = load_config();
        let prov = cfg
            .get_provider(&provider_id)
            .ok_or_else(|| "Service not found.".to_string())?
            .clone();
        discover_models(&prov).map_err(|e| redact_error(&e.to_string(), prov.effective_api_key()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn save_preferences(
    mode: String,
    agent_id: Option<String>,
    provider_id: Option<String>,
    model: Option<String>,
    remember_chat: bool,
) -> Result<(), String> {
    let _guard = config_lock().lock().map_err(|_| "Config lock poisoned.".to_string())?;
    let mut cfg = load_config_strict()?;
    if mode == "agent" {
        if let Some(a) = agent_id {
            cfg.default_agent = Some(a.parse::<AgentKind>().map_err(|e| e.to_string())?);
        }
        cfg.default_provider = None;
        cfg.default_model = None;
    } else if mode == "provider" || mode == "cloud" {
        let new_pid = provider_id.filter(|s| !s.trim().is_empty());
        if cfg.default_provider != new_pid {
            cfg.default_model = None;
        }
        cfg.default_agent = None;
        cfg.default_provider = new_pid;
        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            cfg.default_model = Some(m);
        }
    }
    cfg.default_agent_session_mode = if remember_chat {
        AgentSessionMode::Project { session_id: None }
    } else {
        AgentSessionMode::Stateless
    };
    save_config(&cfg)
}

fn resolve_active_agent(cfg: &AppConfig) -> Result<AgentKind, String> {
    if let Some(a) = cfg.default_agent {
        return Ok(a);
    }
    detect_local_agents()
        .first()
        .map(|a| a.kind)
        .ok_or_else(|| {
            "No AI configured yet. Open Settings to connect a service or install an agent."
                .to_string()
        })
}

fn call_configured_ai_with_session(
    cfg: &AppConfig,
    system: &str,
    prompt: &str,
    session_id: Option<String>,
    persist_session: bool,
) -> Result<AgentRunResult, String> {
    if let Some(provider_id) = cfg.default_provider.as_deref() {
        let prov = cfg
            .get_provider(provider_id)
            .ok_or_else(|| "Configured AI service not found. Open Settings to reconnect.".to_string())?;
        let model = cfg
            .default_model
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .ok_or_else(|| "Choose a model in Settings before asking.".to_string())?;
        let text = chat_completion_text(prov, model, Some(system), prompt)
            .map_err(|e| redact_error(&e.to_string(), prov.effective_api_key()))?;
        return Ok(AgentRunResult {
            text,
            session_id: None,
        });
    }

    let agent_kind = resolve_active_agent(cfg)?;
    let mode = if persist_session {
        AgentSessionMode::Project { session_id }
    } else {
        AgentSessionMode::Stateless
    };
    let model_override = cfg
        .agent_models
        .get(agent_kind.binary_name())
        .map(String::as_str);
    let effort_override = cfg
        .agent_efforts
        .get(agent_kind.binary_name())
        .map(String::as_str);
    run_local_agent_with_options(
        agent_kind,
        &format!("{system}\n\n{prompt}"),
        &mode,
        model_override,
        effort_override,
    )
    .map_err(|e| e.to_string())
}

fn call_configured_ai(
    cfg: &AppConfig,
    system: &str,
    prompt: &str,
    remember_chat: bool,
) -> Result<String, String> {
    Ok(call_configured_ai_with_session(cfg, system, prompt, None, remember_chat)?.text)
}

#[derive(Deserialize)]
struct ChatTurnInput {
    role: String,
    content: String,
}

#[tauri::command]
async fn ask_question(
    project_id: String,
    question: String,
    video_ids: Option<Vec<String>>,
    history: Option<Vec<ChatTurnInput>>,
    session_id: Option<String>,
) -> Result<AnswerPayload, String> {
    let q = question.trim().to_string();
    if q.is_empty() {
        return Err("Type a question first.".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let store = open_store()?;
        let all_videos = store.list_videos(&project_id).map_err(|e| e.to_string())?;
        if all_videos.is_empty() {
            return Err("Add at least one video first in Discover.".to_string());
        }
        let videos: Vec<_> = if let Some(filter_ids) = video_ids {
            let set: std::collections::HashSet<String> = filter_ids.into_iter().collect();
            all_videos
                .into_iter()
                .filter(|v| set.contains(&v.video_id))
                .collect()
        } else {
            all_videos
        };
        if videos.is_empty() {
            return Err("Select at least one source video in the Sources panel.".to_string());
        }
        let title_map: HashMap<String, String> = videos
            .iter()
            .map(|v| (v.video_id.clone(), v.title.clone()))
            .collect();

        // Fetch broader FTS pool (200) so excluded videos never crowd out selected videos.
        let allowed_ids: std::collections::HashSet<&str> =
            videos.iter().map(|v| v.video_id.as_str()).collect();
        let fts_hits: Vec<_> = store
            .search_fts(&project_id, &q, 200)
            .map_err(|e| format!("Search index error: {e}"))?
            .into_iter()
            .filter(|h| allowed_ids.contains(h.video_id.as_str()))
            .collect();

        // Build a diverse context set guaranteeing coverage across videos in the project.
        let mut selected: Vec<(String, f64, String)> = Vec::new();
        let mut seen_keys: std::collections::HashSet<(String, i64)> =
            std::collections::HashSet::new();

        let total_budget = 15usize;
        let per_video_min = if videos.len() <= 5 {
            2usize
        } else if videos.len() <= 15 {
            1usize
        } else {
            0usize
        };

        // Pass 1: guarantee representative chunks from each video (FTS-matched first, else evenly sampled).
        if per_video_min > 0 {
            for v in &videos {
                let mut picked = 0usize;
                for h in fts_hits.iter().filter(|h| h.video_id == v.video_id) {
                    if picked >= per_video_min || selected.len() >= total_budget {
                        break;
                    }
                    let key = (h.video_id.clone(), (h.start_secs * 10.0) as i64);
                    if seen_keys.insert(key) {
                        selected.push((h.video_id.clone(), h.start_secs, h.text.clone()));
                        picked += 1;
                    }
                }
                if picked < per_video_min && selected.len() < total_budget {
                    if let Ok(vchunks) = store.get_chunks_for_video(&project_id, &v.video_id) {
                        let need = (per_video_min - picked).min(vchunks.len());
                        if need > 0 && !vchunks.is_empty() {
                            let step = vchunks.len() as f64 / need as f64;
                            for i in 0..need {
                                if selected.len() >= total_budget {
                                    break;
                                }
                                let idx = ((i as f64) * step).floor() as usize;
                                let c = &vchunks[idx.min(vchunks.len() - 1)];
                                let key = (c.video_id.clone(), (c.start_secs * 10.0) as i64);
                                if seen_keys.insert(key) {
                                    selected.push((c.video_id.clone(), c.start_secs, c.text.clone()));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Pass 2: fill remaining budget with hybrid RRF (embeddings + FTS5) when configured,
        // or FTS5 fallback when no embedding model is set.
        if selected.len() < total_budget {
            let cfg_embed = load_config_strict().ok();
            let mut vec_ranks: Vec<RankHit> = Vec::new();
            let mut chunk_lookup: HashMap<i64, (String, f64, String)> = fts_hits
                .iter()
                .map(|h| (h.chunk_id, (h.video_id.clone(), h.start_secs, h.text.clone())))
                .collect();

            if let Some(ref c) = cfg_embed {
                if let (Some(pid), Some(emodel)) =
                    (c.embedding_provider.as_deref(), c.embedding_model.as_deref())
                {
                    if let Some(prov) = c.get_provider(pid) {
                        if let Ok(q_vecs) = create_embeddings(prov, emodel, &[q.clone()]) {
                            if let Some(q_vec) = q_vecs.into_iter().next() {
                                if let Ok(v_hits) =
                                    store.search_embeddings(&project_id, emodel, &q_vec, 48)
                                {
                                    for vh in v_hits {
                                        if allowed_ids.contains(vh.video_id.as_str()) {
                                            chunk_lookup
                                                .entry(vh.chunk_id)
                                                .or_insert_with(|| {
                                                    (
                                                        vh.video_id.clone(),
                                                        vh.start_secs,
                                                        vh.text.clone(),
                                                    )
                                                });
                                            vec_ranks.push(RankHit {
                                                chunk_id: vh.chunk_id,
                                                score: vh.score,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let fts_ranks: Vec<RankHit> = fts_hits
                .iter()
                .map(|h| RankHit {
                    chunk_id: h.chunk_id,
                    score: h.score,
                })
                .collect();
            if !vec_ranks.is_empty() || !fts_ranks.is_empty() {
                let fused = rrf_fuse(&vec_ranks, &fts_ranks, DEFAULT_RRF_K, total_budget);
                for f in fused {
                    if selected.len() >= total_budget {
                        break;
                    }
                    if let Some((vid, start_secs, text)) = chunk_lookup.get(&f.chunk_id) {
                        let key = (vid.clone(), (*start_secs * 10.0) as i64);
                        if seen_keys.insert(key) {
                            selected.push((vid.clone(), *start_secs, text.clone()));
                        }
                    }
                }
            }
        }

        // If project > 15 videos and FTS matched nothing, evenly sample across videos
        // so we never send zero transcript snippets to the AI.
        if selected.is_empty() {
            for v in videos.iter().take(total_budget) {
                if selected.len() >= total_budget {
                    break;
                }
                if let Ok(vchunks) = store.get_chunks_for_video(&project_id, &v.video_id) {
                    if let Some(c) = vchunks.get(vchunks.len() / 2) {
                        let key = (c.video_id.clone(), (c.start_secs * 10.0) as i64);
                        if seen_keys.insert(key) {
                            selected.push((c.video_id.clone(), c.start_secs, c.text.clone()));
                        }
                    }
                }
            }
        }

        if selected.is_empty() {
            return Err(
                "No transcript text is available in this project yet. Try re-adding a video with captions."
                    .to_string(),
            );
        }

        let mut snippets = Vec::new();
        let mut candidate_citations = Vec::new();
        for (video_id, start_secs, text) in selected {
            let title = title_map
                .get(&video_id)
                .cloned()
                .unwrap_or_else(|| "Video".to_string());
            let label = format!("{} · {}", title, format_timestamp(start_secs));
            candidate_citations.push(Citation {
                video_id: video_id.clone(),
                title: title.clone(),
                start_secs,
                label,
            });
            snippets.push(ContextSnippet {
                video_id,
                title: Some(title),
                start_secs,
                text,
            });
        }

        let cfg = load_config_strict()?;
        let remember = !cfg.default_agent_session_mode.is_stateless();
        let system = "You are a clear, concise research assistant. Answer in the same language as the user's question using the provided video transcripts and the ongoing conversation history. Cite timestamps naturally as [video_id @ mm:ss].";

        // Compute stable hash of selected videos + agent + model to decide whether
        // we can resume the native local-agent conversation without resending transcripts.
        let mut sorted_ids: Vec<&str> = videos.iter().map(|v| v.video_id.as_str()).collect();
        sorted_ids.sort_unstable();
        let active_agent_opt = if cfg.default_provider.is_none() {
            resolve_active_agent(&cfg).ok()
        } else {
            None
        };
        let active_agent_slug = active_agent_opt.map(|a| a.binary_name().to_string());
        let active_agent_model = active_agent_slug
            .as_deref()
            .and_then(|k| cfg.agent_models.get(k))
            .map(String::as_str)
            .unwrap_or("");
        let source_hash = yt_brain_store::sha256_hex(&format!(
            "{}|{}|{}|{}",
            project_id,
            sorted_ids.join(","),
            active_agent_slug.as_deref().unwrap_or(""),
            active_agent_model
        ));

        let mut target_session_id = session_id.filter(|s| !s.trim().is_empty());

        // Check if we can resume an existing native agent session for this chat thread.
        let reusable_agent_session: Option<String> = if remember {
            if let (Some(sid), Some(slug)) =
                (target_session_id.as_deref(), active_agent_slug.as_deref())
            {
                store
                    .get_chat_session_agent_state(sid)
                    .ok()
                    .flatten()
                    .and_then(|(saved_kind, saved_sid, saved_hash)| {
                        if saved_kind.as_deref() == Some(slug)
                            && saved_hash.as_deref() == Some(source_hash.as_str())
                        {
                            saved_sid.filter(|s| !s.trim().is_empty())
                        } else {
                            None
                        }
                    })
            } else {
                None
            }
        } else {
            None
        };

        let mut reused_session = false;
        let run_result: AgentRunResult = if let Some(prev_agent_sid) = reusable_agent_session {
            // Send only compact top-4 matched excerpts alongside the follow-up question
            // so newly relevant evidence is never dropped while saving most tokens.
            let delta_context: String = snippets
                .iter()
                .take(4)
                .map(|s| {
                    format!(
                        "[{} @ {}] {}",
                        s.video_id,
                        format_timestamp(s.start_secs),
                        s.text.trim()
                    )
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            let follow_up_prompt = format!(
                "Follow-up question (answer in the same language as the question and cite timestamps strictly as [video_id @ mm:ss]):\n\n{q}\n\nRelevant excerpts for this follow-up:\n{delta_context}"
            );
            match call_configured_ai_with_session(
                &cfg,
                "Continue answering concisely using the transcripts in this conversation and the excerpts below.",
                &follow_up_prompt,
                Some(prev_agent_sid),
                true,
            ) {
                Ok(res) => {
                    reused_session = true;
                    res
                }
                Err(_) => {
                    // Gracefully fall back to a fresh full turn if the native CLI session expired or was removed.
                    let chat_history: Vec<(String, String)> = if let Some(in_memory) = history {
                        let skip = in_memory.len().saturating_sub(12);
                        in_memory
                            .into_iter()
                            .skip(skip)
                            .map(|m| (m.role, m.content))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let prompt = build_cited_rag_prompt(&q, &snippets, &chat_history);
                    call_configured_ai_with_session(&cfg, system, &prompt, None, remember)?
                }
            }
        } else {
            // Always include recent turns from the active chat thread so follow-up questions
            // naturally have conversational context. `remember` strictly controls disk persistence.
            let chat_history: Vec<(String, String)> = if let Some(in_memory) = history {
                let skip = in_memory.len().saturating_sub(12);
                in_memory
                    .into_iter()
                    .skip(skip)
                    .map(|m| (m.role, m.content))
                    .collect()
            } else if remember {
                let all = store
                    .list_chat_messages(&project_id)
                    .map_err(|e| format!("Could not load conversation history: {e}"))?;
                let skip = all.len().saturating_sub(12);
                all.into_iter()
                    .skip(skip)
                    .map(|m| (m.role, m.content))
                    .collect()
            } else {
                Vec::new()
            };
            let prompt = build_cited_rag_prompt(&q, &snippets, &chat_history);
            call_configured_ai_with_session(&cfg, system, &prompt, None, remember)?
        };
        let answer = run_result.text;

        // Validate citations strictly by matching both video_id AND timestamp (mm:ss)
        // when inline markers appear; otherwise return only video_id-matched citations.
        let exact_referenced: Vec<Citation> = candidate_citations
            .iter()
            .filter(|c| {
                if !title_map.contains_key(&c.video_id) {
                    return false;
                }
                let ts = format_timestamp(c.start_secs);
                answer.contains(&c.video_id) && answer.contains(&ts)
            })
            .map(|c| Citation {
                video_id: c.video_id.clone(),
                title: c.title.clone(),
                start_secs: c.start_secs,
                label: c.label.clone(),
            })
            .collect();
        let citations = if !exact_referenced.is_empty() {
            exact_referenced
        } else {
            candidate_citations
                .iter()
                .filter(|c| answer.contains(&c.video_id) && title_map.contains_key(&c.video_id))
                .map(|c| Citation {
                    video_id: c.video_id.clone(),
                    title: c.title.clone(),
                    start_secs: c.start_secs,
                    label: c.label.clone(),
                })
                .collect()
        };

        // Strictly respect privacy toggle & create chat session ONLY after AI reply succeeds
        // (so failed first requests never leave empty orphan conversations).
        let returned_session_id = if remember {
            let sid = match target_session_id {
                Some(existing) => existing,
                None => {
                    let short_title: String = q.chars().take(48).collect();
                    let created = store
                        .create_chat_session(&project_id, &short_title)
                        .map_err(|e| format!("Failed to create chat session: {e}"))?;
                    created.id
                }
            };
            store
                .append_session_message(&project_id, &sid, "user", &q)
                .map_err(|e| format!("Answer received, but failed to save question: {e}"))?;
            store
                .append_session_message(&project_id, &sid, "assistant", &answer)
                .map_err(|e| format!("Answer received, but failed to save reply: {e}"))?;
            if let Some(ref new_agent_sid) = run_result.session_id {
                let _ = store.set_chat_session_agent_state(
                    &sid,
                    active_agent_slug.as_deref(),
                    Some(new_agent_sid.as_str()),
                    Some(source_hash.as_str()),
                );
            } else {
                // Cloud provider (or non-resumable agent) answered: invalidate any stale native
                // session so switching back to a native agent never loses intervening turns.
                let _ = store.set_chat_session_agent_state(&sid, None, None, None);
            }
            Some(sid)
        } else {
            None
        };
        Ok(AnswerPayload {
            answer,
            citations,
            reused_session,
            session_id: returned_session_id,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn generate_skill_preview(
    project_id: String,
    name: String,
    description: Option<String>,
    video_ids: Option<Vec<String>>,
) -> Result<String, String> {
    let clean_name = slugify(&name);
    if clean_name.is_empty() {
        return Err("Enter a name for the skill.".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let store = open_store()?;
        let all_videos = store.list_videos(&project_id).map_err(|e| e.to_string())?;
        if all_videos.is_empty() {
            return Err("Add at least one video first in Discover.".to_string());
        }
        let videos: Vec<_> = if let Some(filter_ids) = video_ids {
            let set: std::collections::HashSet<String> = filter_ids.into_iter().collect();
            all_videos
                .into_iter()
                .filter(|v| set.contains(&v.video_id))
                .collect()
        } else {
            all_videos
        };
        if videos.is_empty() {
            return Err("Select at least one video for the skill.".to_string());
        }
        let mut sources = Vec::new();
        for v in &videos {
            if let Ok(Some(s)) = store.get_video_summary(&project_id, &v.video_id) {
                sources.push((v.video_id.clone(), v.title.clone(), s.content));
            } else {
                let chunks = store
                    .get_chunks_for_video(&project_id, &v.video_id)
                    .map_err(|e| e.to_string())?;
                let max_samples = 12usize;
                let sampled: Vec<_> = if chunks.len() <= max_samples {
                    chunks.iter().collect()
                } else {
                    let step = (chunks.len() - 1) as f64 / (max_samples - 1) as f64;
                    (0..max_samples)
                        .map(|i| &chunks[((i as f64) * step).round() as usize])
                        .collect()
                };
                let excerpt = sampled
                    .into_iter()
                    .map(|c| {
                        format!(
                            "[{} @ {}] {}",
                            v.video_id,
                            format_timestamp(c.start_secs),
                            c.text.trim()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
                if !excerpt.is_empty() {
                    sources.push((v.video_id.clone(), v.title.clone(), excerpt));
                }
            }
        }
        let consolidated = store
            .get_project_summary(&project_id)
            .ok()
            .flatten()
            .map(|s| s.content);
        let desc = description
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty());
        let prompt = build_skill_export_prompt(
            &clean_name,
            desc.as_deref(),
            &sources,
            consolidated.as_deref(),
        );
        let cfg = load_config();
        let system = "You write clear, reusable SKILL.md instruction guides distilled from video transcripts.";
        call_configured_ai(&cfg, system, &prompt, false)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn save_skill_file(name: String, content: String, overwrite: Option<bool>) -> Result<String, String> {
    let clean = slugify(&name);
    if clean.is_empty() {
        return Err("Enter a name for the skill.".to_string());
    }
    let path = skill_dir_for(&clean).join("SKILL.md");
    if path.exists() && !overwrite.unwrap_or(false) {
        return Err(format!(
            "EXISTS:A skill named \"{clean}\" already exists at {}.",
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp_path = path.with_extension(format!("md.tmp-{}", std::process::id()));
    std::fs::write(&tmp_path, content).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp_path, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        e.to_string()
    })?;
    Ok(path.display().to_string())
}

#[tauri::command]
fn open_data_dir() -> Result<(), String> {
    let dir = db_path()
        .parent()
        .map(PathBuf::from)
        .ok_or_else(|| "Library folder not found.".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    open::that(dir).map_err(|e| e.to_string())
}

#[tauri::command]
fn reveal_skill_dir(name: String) -> Result<(), String> {
    let clean = slugify(&name);
    let dir = skill_dir_for(&clean);
    if dir.exists() {
        open::that(dir).map_err(|e| e.to_string())
    } else if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        open::that(parent).map_err(|e| e.to_string())
    } else {
        Err("Folder not found.".to_string())
    }
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Unsupported link.".to_string());
    }
    open::that(url).map_err(|e| e.to_string())
}

// ---- Chat sessions commands ----

#[tauri::command]
fn list_chat_sessions(project_id: String) -> Result<Vec<ChatSession>, String> {
    let store = open_store()?;
    store
        .list_chat_sessions(&project_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn create_chat_session(project_id: String, title: String) -> Result<ChatSession, String> {
    let store = open_store()?;
    store
        .create_chat_session(&project_id, &title)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_chat_session(session_id: String, title: String) -> Result<(), String> {
    let store = open_store()?;
    store
        .rename_chat_session(&session_id, &title)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn delete_chat_session(session_id: String) -> Result<(), String> {
    let store = open_store()?;
    store
        .delete_chat_session(&session_id)
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn get_chat_session_messages(session_id: String) -> Result<Vec<ChatTurnDto>, String> {
    let store = open_store()?;
    let msgs = store
        .list_session_messages(&session_id)
        .map_err(|e| e.to_string())?;
    Ok(msgs
        .into_iter()
        .map(|m| ChatTurnDto {
            role: m.role,
            content: m.content,
        })
        .collect())
}

// ---- Project-wide transcript keyword search ----

#[tauri::command]
fn search_project_transcripts(
    project_id: String,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<TranscriptSearchHit>, String> {
    let clean = query.trim();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    let store = open_store()?;
    store
        .search_transcripts_in_project(&project_id, clean, limit.unwrap_or(50).clamp(1, 200))
        .map_err(|e| e.to_string())
}

// ---- Move / copy videos between projects ----

#[tauri::command]
fn copy_video_to_project(
    source_project_id: String,
    video_id: String,
    target_project_id: String,
) -> Result<bool, String> {
    let store = open_store()?;
    store
        .copy_video_to_project(&source_project_id, &video_id, &target_project_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn move_video_to_project(
    source_project_id: String,
    video_id: String,
    target_project_id: String,
) -> Result<bool, String> {
    let store = open_store()?;
    store
        .move_video_to_project(&source_project_id, &video_id, &target_project_id)
        .map_err(|e| e.to_string())
}

// ---- Video notes & tags ----

#[derive(Serialize)]
struct VideoMetaDto {
    note: String,
    tags: Vec<String>,
}

#[tauri::command]
fn get_video_meta(project_id: String, video_id: String) -> Result<VideoMetaDto, String> {
    let store = open_store()?;
    let note = store
        .get_video_note(&project_id, &video_id)
        .map_err(|e| e.to_string())?;
    let tags = store
        .list_video_tags(&project_id, &video_id)
        .map_err(|e| e.to_string())?;
    Ok(VideoMetaDto { note, tags })
}

#[tauri::command]
fn save_video_note(project_id: String, video_id: String, content: String) -> Result<(), String> {
    let store = open_store()?;
    store
        .set_video_note(&project_id, &video_id, &content)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_video_tags(
    project_id: String,
    video_id: String,
    tags: Vec<String>,
) -> Result<(), String> {
    let store = open_store()?;
    store
        .set_video_tags(&project_id, &video_id, &tags)
        .map_err(|e| e.to_string())
}

// ---- Optional embeddings config & project indexing ----

#[tauri::command]
fn save_embedding_preferences(
    provider_id: Option<String>,
    model: Option<String>,
) -> Result<(), String> {
    let _guard = config_lock().lock().map_err(|_| "Config lock poisoned.".to_string())?;
    let mut cfg = load_config_strict()?;
    cfg.embedding_provider = provider_id.filter(|s| !s.trim().is_empty());
    cfg.embedding_model = model.filter(|s| !s.trim().is_empty());
    save_config(&cfg)
}

#[tauri::command]
async fn index_project_embeddings(project_id: String) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = load_config_strict()?;
        let pid = cfg
            .embedding_provider
            .as_deref()
            .ok_or_else(|| "Choose an embedding provider in Settings first.".to_string())?;
        let emodel = cfg
            .embedding_model
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .ok_or_else(|| "Choose an embedding model in Settings first.".to_string())?;
        let prov = cfg
            .get_provider(pid)
            .ok_or_else(|| "Embedding provider not found.".to_string())?;
        let store = open_store()?;
        let chunks = store
            .get_chunks_for_project(&project_id)
            .map_err(|e| e.to_string())?;
        let mut to_embed = Vec::new();
        for c in chunks {
            if let Ok(Some(cached)) = store.lookup_embedding_by_hash(emodel, &c.content_hash) {
                let _ = store.upsert_embedding(c.id, emodel, &c.content_hash, &cached);
            } else {
                to_embed.push(c);
            }
        }
        let mut indexed = 0usize;
        for batch in to_embed.chunks(16) {
            let texts: Vec<String> = batch.iter().map(|c| c.text.clone()).collect();
            let vecs = create_embeddings(prov, emodel, &texts)
                .map_err(|e| redact_error(&e.to_string(), prov.effective_api_key()))?;
            for (c, v) in batch.iter().zip(vecs.into_iter()) {
                store
                    .upsert_embedding(c.id, emodel, &c.content_hash, &v)
                    .map_err(|e| e.to_string())?;
                indexed += 1;
            }
        }
        Ok(indexed)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---- Multi-URL lookup for bulk paste ----

#[tauri::command]
async fn lookup_urls_batch(raw_text: String) -> Result<Vec<SearchResultDto>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for token in raw_text
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Ok(vid) = extract_video_id(token) {
                if seen.insert(vid.clone()) {
                    let (title, channel) = fetch_oembed_meta(&vid);
                    out.push(SearchResultDto {
                        id: vid.clone(),
                        title,
                        channel,
                        duration_secs: None,
                        duration_label: String::new(),
                        description: None,
                        url: format!("https://www.youtube.com/watch?v={vid}"),
                        thumbnail_url: format!("https://i.ytimg.com/vi/{vid}/mqdefault.jpg"),
                    });
                }
            }
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---- Safe SQLite database backup ----

#[tauri::command]
fn save_agent_model(agent_id: String, model: Option<String>) -> Result<(), String> {
    let _guard = config_lock().lock().map_err(|_| "Config lock poisoned.".to_string())?;
    let mut cfg = load_config_strict()?;
    let key = agent_id.trim().to_ascii_lowercase();
    if key.is_empty() {
        return Err("Invalid agent id.".to_string());
    }
    match model.map(|m| m.trim().to_string()).filter(|m| !m.is_empty()) {
        Some(m) => {
            cfg.agent_models.insert(key, m);
        }
        None => {
            cfg.agent_models.remove(&key);
        }
    }
    save_config(&cfg)
}

#[tauri::command]
fn save_agent_effort(agent_id: String, effort: Option<String>) -> Result<(), String> {
    let _guard = config_lock().lock().map_err(|_| "Config lock poisoned.".to_string())?;
    let mut cfg = load_config_strict()?;
    let key = agent_id.trim().to_ascii_lowercase();
    if key.is_empty() {
        return Err("Invalid agent id.".to_string());
    }
    match effort
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
    {
        Some(e) => {
            cfg.agent_efforts.insert(key, e);
        }
        None => {
            cfg.agent_efforts.remove(&key);
        }
    }
    save_config(&cfg)
}

#[tauri::command]
fn get_agent_effort_levels(agent_id: String) -> Vec<String> {
    agent_id
        .parse::<AgentKind>()
        .map(|k| {
            supported_effort_levels(k)
                .iter()
                .map(|s| (*s).to_string())
                .collect()
        })
        .unwrap_or_default()
}

#[tauri::command]
async fn list_agent_models(agent_id: String) -> Result<Vec<AgentModelEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let kind = agent_id.parse::<AgentKind>().map_err(|e| e.to_string())?;
        core_list_agent_models(kind).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn restore_library_backup(backup_path: String) -> Result<(), String> {
    let src = PathBuf::from(backup_path.trim());
    if !src.is_file() {
        return Err("Backup file not found.".to_string());
    }
    // Validate the backup opens cleanly as a yt-brain SQLite store before touching live data.
    let probe = Store::open(&src).map_err(|e| format!("Invalid backup file: {e}"))?;
    let _ = probe.list_projects().map_err(|e| format!("Invalid backup schema: {e}"))?;
    drop(probe);

    let target = db_path();
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if target.exists() {
        let safety = target.with_extension("db.pre-restore");
        let _ = std::fs::copy(&target, &safety);
    }
    // Remove stale WAL/SHM files before copying restored snapshot.
    let _ = std::fs::remove_file(target.with_extension("db-wal"));
    let _ = std::fs::remove_file(target.with_extension("db-shm"));
    std::fs::copy(&src, &target).map_err(|e| format!("Failed to restore backup: {e}"))?;
    Ok(())
}

#[tauri::command]
fn export_library_backup() -> Result<String, String> {
    let store = open_store()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let base_dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    let dest = base_dir.join(format!("yt-brain-backup-{stamp}.db"));
    store.backup_to_path(&dest).map_err(|e| e.to_string())?;
    Ok(dest.display().to_string())
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_bootstrap,
            create_project,
            rename_project,
            delete_project,
            list_videos,
            delete_video,
            get_video_transcript,
            clear_chat_history,
            search_youtube,
            add_video,
            connect_provider,
            remove_provider,
            load_provider_models,
            save_preferences,
            ask_question,
            generate_skill_preview,
            save_skill_file,
            open_data_dir,
            reveal_skill_dir,
            open_external_url,
            list_chat_sessions,
            create_chat_session,
            rename_chat_session,
            delete_chat_session,
            get_chat_session_messages,
            search_project_transcripts,
            copy_video_to_project,
            move_video_to_project,
            get_video_meta,
            save_video_note,
            save_video_tags,
            save_embedding_preferences,
            index_project_embeddings,
            lookup_urls_batch,
            export_library_backup,
            restore_library_backup,
            save_agent_model,
            save_agent_effort,
            get_agent_effort_levels,
            list_agent_models,
        ])
        .run(tauri::generate_context!())
        .expect("error while running yt-brain");
}
