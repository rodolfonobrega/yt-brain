use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::{AgentKind, AgentSessionMode};
use crate::error::CoreError;

const AGENT_TIMEOUT: Duration = Duration::from_secs(120);
const MODEL_LIST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_AGENT_OUTPUT_BYTES: usize = 1024 * 1024; // 1 MiB
const MAX_ERROR_DETAIL_CHARS: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentModelEntry {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRunResult {
    pub text: String,
    pub session_id: Option<String>,
}

/// Supported reasoning effort / thinking levels for each local agent CLI.
pub fn supported_effort_levels(kind: AgentKind) -> &'static [&'static str] {
    match kind {
        AgentKind::Antigravity => &["none", "low", "medium", "high", "xhigh", "max"],
        AgentKind::Claude => &["low", "medium", "high", "max"],
        AgentKind::Codex => &["low", "medium", "high", "xhigh"],
        AgentKind::Pi => &["off", "minimal", "low", "medium", "high", "xhigh", "max"],
        AgentKind::OpenCode => &[],
    }
}

/// Parse `agy models` stdout (`id\tLabel`).
pub fn parse_agy_models(stdout: &str) -> Vec<AgentModelEntry> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.to_ascii_lowercase().starts_with("fetching ")
            || trimmed.starts_with("---")
        {
            continue;
        }
        let (id, label) = if let Some((left, right)) = trimmed.split_once('\t') {
            (left.trim(), Some(right.trim().to_string()).filter(|s| !s.is_empty()))
        } else {
            let mut parts = trimmed.split_whitespace();
            let Some(first) = parts.next() else { continue };
            let rest = parts.collect::<Vec<_>>().join(" ");
            (first, if rest.is_empty() { None } else { Some(rest) })
        };
        if !id.is_empty() && !id.contains(' ') {
            out.push(AgentModelEntry {
                id: id.to_string(),
                label,
            });
        }
    }
    out
}

/// Parse `opencode models` stdout (one `provider/model` per line).
pub fn parse_opencode_models(stdout: &str) -> Vec<AgentModelEntry> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.contains(' ') || !trimmed.contains('/') {
            continue;
        }
        let label = trimmed.split_once('/').map(|(_, m)| m.to_string());
        out.push(AgentModelEntry {
            id: trimmed.to_string(),
            label,
        });
    }
    out
}

/// Parse `pi --list-models` tabular stdout (`provider  model  context  ...`).
pub fn parse_pi_models(stdout: &str) -> Vec<AgentModelEntry> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 2 {
            continue;
        }
        if cols[0].eq_ignore_ascii_case("provider") && cols[1].eq_ignore_ascii_case("model") {
            continue;
        }
        let id = format!("{}/{}", cols[0], cols[1]);
        out.push(AgentModelEntry {
            id,
            label: Some(cols[1].to_string()),
        });
    }
    out
}

/// Dynamically discover models exposed by a local agent CLI (never hardcoded).
/// Returns an empty list for CLIs that do not provide a model-listing subcommand.
pub fn list_agent_models(kind: AgentKind) -> Result<Vec<AgentModelEntry>, CoreError> {
    let args: &[&str] = match kind {
        AgentKind::Antigravity => &["models"],
        AgentKind::OpenCode => &["models"],
        AgentKind::Pi => &["--list-models"],
        AgentKind::Claude | AgentKind::Codex => return Ok(Vec::new()),
    };
    let detected =
        find_agent(kind).ok_or_else(|| CoreError::AgentNotFound(kind.binary_name().to_string()))?;

    let mut cmd = Command::new(&detected.path);
    cmd.args(args)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn()?;
    let stdout_handle = child.stdout.take().map(|out| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            let _ = out.take(MAX_AGENT_OUTPUT_BYTES as u64).read_to_end(&mut buf);
            buf
        })
    });
    let stderr_handle = child.stderr.take().map(|err| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            let _ = err.take(MAX_AGENT_OUTPUT_BYTES as u64).read_to_end(&mut buf);
            buf
        })
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait()? {
            Some(s) => break s,
            None => {
                if start.elapsed() >= MODEL_LIST_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(CoreError::AgentFailed {
                        agent: kind.binary_name().to_string(),
                        code: None,
                        stderr: "Timed out while listing models.".to_string(),
                    });
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        }
    };

    let stdout_buf = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr_buf = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if !status.success() {
        let stderr = sanitize_detail(&String::from_utf8_lossy(&stderr_buf));
        let stdout = sanitize_detail(&String::from_utf8_lossy(&stdout_buf));
        return Err(CoreError::AgentFailed {
            agent: kind.binary_name().to_string(),
            code: status.code(),
            stderr: if !stderr.is_empty() { stderr } else { stdout },
        });
    }

    let text = String::from_utf8_lossy(&stdout_buf);
    let parsed = match kind {
        AgentKind::Antigravity => parse_agy_models(&text),
        AgentKind::OpenCode => parse_opencode_models(&text),
        AgentKind::Pi => parse_pi_models(&text),
        AgentKind::Claude | AgentKind::Codex => Vec::new(),
    };
    Ok(parsed)
}

/// Extract `(response_text, session_id)` from JSON or plain-text agent output.
pub fn parse_agent_json_output(kind: AgentKind, raw: &str) -> Option<AgentRunResult> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        let session_id = val
            .get("conversation_id")
            .or_else(|| val.get("session_id"))
            .or_else(|| val.get("sessionId"))
            .or_else(|| val.get("thread_id"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let text = match kind {
            AgentKind::Antigravity => val
                .get("response")
                .or_else(|| val.get("result"))
                .and_then(|v| v.as_str()),
            AgentKind::Claude => val
                .get("result")
                .or_else(|| val.get("response"))
                .and_then(|v| v.as_str()),
            _ => val
                .get("response")
                .or_else(|| val.get("result"))
                .or_else(|| val.get("text"))
                .and_then(|v| v.as_str()),
        };
        if let Some(t) = text.map(str::trim).filter(|s| !s.is_empty()) {
            return Some(AgentRunResult {
                text: t.to_string(),
                session_id,
            });
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedAgent {
    pub kind: AgentKind,
    pub binary: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentInvocation {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub stdin_prompt: Option<String>,
}

/// Detect which local coding agents (`claude`, `codex`, `opencode`, `agy`, `pi`) exist in `PATH`.
pub fn detect_local_agents() -> Vec<DetectedAgent> {
    AgentKind::all()
        .iter()
        .filter_map(|&kind| find_agent(kind))
        .collect()
}

/// Look up a single agent binary in `PATH`.
pub fn find_agent(kind: AgentKind) -> Option<DetectedAgent> {
    let binary = kind.binary_name();
    let path = find_in_path(binary)?;
    Some(DetectedAgent {
        kind,
        binary: binary.to_string(),
        path,
    })
}

fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        #[cfg(windows)]
        {
            let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_string());
            for ext in exts.split(';').filter(|e| !e.trim().is_empty()) {
                let candidate = dir.join(format!("{binary}{}", ext.trim().to_ascii_lowercase()));
                if is_executable(&candidate) {
                    return Some(candidate);
                }
                let candidate_upper = dir.join(format!("{binary}{}", ext.trim()));
                if is_executable(&candidate_upper) {
                    return Some(candidate_upper);
                }
            }
        }
        let candidate = dir.join(binary);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Build the CLI invocation for a local coding agent.
/// In `AgentSessionMode::Stateless` (the default), passes ephemeral/no-persistence flags
/// and read-only / restricted settings where supported by each CLI.
/// Large prompts are sent over stdin for agents that support it to avoid OS ARG_MAX limits
/// and keep transcript content out of process listings.
pub fn build_agent_command(
    kind: AgentKind,
    program: &Path,
    prompt: &str,
    session_mode: &AgentSessionMode,
) -> AgentInvocation {
    let (args, stdin_prompt) = match (kind, session_mode) {
        (AgentKind::Claude, AgentSessionMode::Stateless) => (
            vec![
                "-p".to_string(),
                "--no-session-persistence".to_string(),
                "--output-format".to_string(),
                "text".to_string(),
            ],
            Some(prompt.to_string()),
        ),
        (
            AgentKind::Claude,
            AgentSessionMode::Project {
                session_id: Some(id),
            },
        ) => (
            vec![
                "-p".to_string(),
                "--resume".to_string(),
                id.clone(),
                "--output-format".to_string(),
                "text".to_string(),
            ],
            Some(prompt.to_string()),
        ),
        (AgentKind::Claude, AgentSessionMode::Project { session_id: None }) => (
            vec![
                "-p".to_string(),
                "--output-format".to_string(),
                "text".to_string(),
            ],
            Some(prompt.to_string()),
        ),

        (AgentKind::Codex, AgentSessionMode::Stateless) => (
            vec![
                "exec".to_string(),
                "--ephemeral".to_string(),
                "--sandbox".to_string(),
                "read-only".to_string(),
                "--skip-git-repo-check".to_string(),
                "-".to_string(),
            ],
            Some(prompt.to_string()),
        ),
        (
            AgentKind::Codex,
            AgentSessionMode::Project {
                session_id: Some(id),
            },
        ) => (
            vec![
                "exec".to_string(),
                "resume".to_string(),
                "--skip-git-repo-check".to_string(),
                id.clone(),
                "-".to_string(),
            ],
            Some(prompt.to_string()),
        ),
        (AgentKind::Codex, AgentSessionMode::Project { session_id: None }) => (
            vec![
                "exec".to_string(),
                "--sandbox".to_string(),
                "read-only".to_string(),
                "--skip-git-repo-check".to_string(),
                "-".to_string(),
            ],
            Some(prompt.to_string()),
        ),

        (AgentKind::OpenCode, AgentSessionMode::Stateless) => (
            vec!["run".to_string(), "--archived".to_string(), prompt.to_string()],
            None,
        ),
        (
            AgentKind::OpenCode,
            AgentSessionMode::Project {
                session_id: Some(id),
            },
        ) => (
            vec![
                "run".to_string(),
                "--session".to_string(),
                id.clone(),
                prompt.to_string(),
            ],
            None,
        ),
        (AgentKind::OpenCode, AgentSessionMode::Project { session_id: None }) => {
            (vec!["run".to_string(), prompt.to_string()], None)
        }

        (AgentKind::Antigravity, AgentSessionMode::Stateless) => (
            vec![
                "-p".to_string(),
                prompt.to_string(),
                "--disable-slash-commands".to_string(),
            ],
            None,
        ),
        (
            AgentKind::Antigravity,
            AgentSessionMode::Project {
                session_id: Some(id),
            },
        ) => (
            vec![
                "-p".to_string(),
                prompt.to_string(),
                "--conversation".to_string(),
                id.clone(),
                "--disable-slash-commands".to_string(),
            ],
            None,
        ),
        (AgentKind::Antigravity, AgentSessionMode::Project { session_id: None }) => (
            vec![
                "-p".to_string(),
                prompt.to_string(),
                "--disable-slash-commands".to_string(),
            ],
            None,
        ),

        (AgentKind::Pi, AgentSessionMode::Stateless) => (
            vec![
                "-p".to_string(),
                "--no-session".to_string(),
                prompt.to_string(),
            ],
            None,
        ),
        (
            AgentKind::Pi,
            AgentSessionMode::Project {
                session_id: Some(id),
            },
        ) => (
            vec![
                "-p".to_string(),
                "--session".to_string(),
                id.clone(),
                prompt.to_string(),
            ],
            None,
        ),
        (AgentKind::Pi, AgentSessionMode::Project { session_id: None }) => {
            (vec!["-p".to_string(), prompt.to_string()], None)
        }
    };

    AgentInvocation {
        program: program.to_path_buf(),
        args,
        stdin_prompt,
    }
}

fn sanitize_detail(raw: &str) -> String {
    let collapsed = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.chars().count() > MAX_ERROR_DETAIL_CHARS {
        let truncated: String = collapsed.chars().take(MAX_ERROR_DETAIL_CHARS).collect();
        format!("{truncated}…")
    } else {
        collapsed
    }
}

/// Run a local coding agent with optional `--model`, `--effort`/`--thinking`, and session reuse.
/// When `session_mode` is `AgentSessionMode::Project`, requests JSON output where supported
/// (`agy`, `claude`) so the caller can capture and persist the native session/conversation ID
/// and avoid resending transcript chunks on follow-up questions.
pub fn run_local_agent_with_options(
    kind: AgentKind,
    prompt: &str,
    session_mode: &AgentSessionMode,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<AgentRunResult, CoreError> {
    let detected =
        find_agent(kind).ok_or_else(|| CoreError::AgentNotFound(kind.binary_name().to_string()))?;
    let mut invocation = build_agent_command(kind, &detected.path, prompt, session_mode);

    let capture_json = matches!(session_mode, AgentSessionMode::Project { .. })
        && matches!(kind, AgentKind::Antigravity | AgentKind::Claude);

    if capture_json {
        match kind {
            AgentKind::Antigravity => {
                invocation.args.push("--output-format".to_string());
                invocation.args.push("json".to_string());
            }
            AgentKind::Claude => {
                if let Some(pos) = invocation.args.iter().position(|a| a == "--output-format") {
                    if let Some(next) = invocation.args.get_mut(pos + 1) {
                        *next = "json".to_string();
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
        match kind {
            AgentKind::Claude | AgentKind::Antigravity | AgentKind::Pi => {
                invocation.args.insert(0, m.to_string());
                invocation.args.insert(0, "--model".to_string());
            }
            AgentKind::Codex | AgentKind::OpenCode => {
                invocation.args.insert(1, m.to_string());
                invocation.args.insert(1, "--model".to_string());
            }
        }
    }

    if let Some(eff) = effort.map(str::trim).filter(|s| !s.is_empty()) {
        let eff_lower = eff.to_ascii_lowercase();
        if supported_effort_levels(kind).contains(&eff_lower.as_str()) {
            match kind {
                AgentKind::Antigravity | AgentKind::Claude => {
                    invocation.args.insert(0, eff_lower);
                    invocation.args.insert(0, "--effort".to_string());
                }
                AgentKind::Codex => {
                    // Only insert --effort after `exec` (not `exec resume`, which uses config).
                    let is_resume = invocation.args.get(1).map(String::as_str) == Some("resume");
                    if !is_resume {
                        invocation.args.insert(1, eff_lower);
                        invocation.args.insert(1, "--effort".to_string());
                    }
                }
                AgentKind::Pi => {
                    invocation.args.insert(0, eff_lower);
                    invocation.args.insert(0, "--thinking".to_string());
                }
                AgentKind::OpenCode => {}
            }
        }
    }

    let raw = exec_agent_invocation(kind, invocation)?;
    if capture_json {
        if let Some(parsed) = parse_agent_json_output(kind, &raw) {
            return Ok(parsed);
        }
    }
    Ok(AgentRunResult {
        text: raw,
        session_id: match session_mode {
            AgentSessionMode::Project { session_id } => session_id.clone(),
            AgentSessionMode::Stateless => None,
        },
    })
}

/// Run a local coding agent with an optional `--model` override.
pub fn run_local_agent_with_model(
    kind: AgentKind,
    prompt: &str,
    session_mode: &AgentSessionMode,
    model: Option<&str>,
) -> Result<String, CoreError> {
    Ok(run_local_agent_with_options(kind, prompt, session_mode, model, None)?.text)
}

/// Run a local coding agent with the given `session_mode`.
/// Enforces a timeout, bounded stdout/stderr reading, and rejects empty output on exit 0.
pub fn run_local_agent(
    kind: AgentKind,
    prompt: &str,
    session_mode: &AgentSessionMode,
) -> Result<String, CoreError> {
    run_local_agent_with_model(kind, prompt, session_mode, None)
}

fn exec_agent_invocation(
    kind: AgentKind,
    invocation: AgentInvocation,
) -> Result<String, CoreError> {

    let mut cmd = Command::new(&invocation.program);
    cmd.args(&invocation.args)
        .current_dir(std::env::temp_dir())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if invocation.stdin_prompt.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd.spawn()?;

    if let Some(stdin_text) = invocation.stdin_prompt {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = std::thread::spawn(move || {
                let _ = stdin.write_all(stdin_text.as_bytes());
            });
        }
    }

    let stdout_handle = child.stdout.take().map(|out| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            let _ = out.take(MAX_AGENT_OUTPUT_BYTES as u64).read_to_end(&mut buf);
            buf
        })
    });
    let stderr_handle = child.stderr.take().map(|err| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            let _ = err.take(MAX_AGENT_OUTPUT_BYTES as u64).read_to_end(&mut buf);
            buf
        })
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait()? {
            Some(s) => break s,
            None => {
                if start.elapsed() >= AGENT_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(CoreError::AgentFailed {
                        agent: kind.binary_name().to_string(),
                        code: None,
                        stderr: format!("Timed out after {}s.", AGENT_TIMEOUT.as_secs()),
                    });
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    };

    let stdout_buf = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr_buf = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if !status.success() {
        let stderr = sanitize_detail(&String::from_utf8_lossy(&stderr_buf));
        let stdout = sanitize_detail(&String::from_utf8_lossy(&stdout_buf));
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(CoreError::AgentFailed {
            agent: kind.binary_name().to_string(),
            code: status.code(),
            stderr: detail,
        });
    }

    let answer = String::from_utf8_lossy(&stdout_buf).trim().to_string();
    if answer.is_empty() {
        let stderr = sanitize_detail(&String::from_utf8_lossy(&stderr_buf));
        return Err(CoreError::AgentFailed {
            agent: kind.binary_name().to_string(),
            code: status.code(),
            stderr: if stderr.is_empty() {
                "Agent returned an empty response.".to_string()
            } else {
                stderr
            },
        });
    }

    Ok(answer)
}

/// Convenience helper that runs a local agent in default `Stateless` mode.
pub fn run_local_agent_stateless(kind: AgentKind, prompt: &str) -> Result<String, CoreError> {
    run_local_agent(kind, prompt, &AgentSessionMode::Stateless)
}
