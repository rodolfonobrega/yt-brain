export interface Project {
  id: string;
  name: string;
  description: string | null;
  video_count: number;
}

export interface Video {
  id: number;
  project_id: string;
  video_id: string;
  title: string;
  channel: string | null;
  duration_secs: number | null;
  url: string;
}

export interface TranscriptLine {
  start_secs: number;
  duration_secs: number;
  text: string;
}

export interface PublicProvider {
  id: string;
  name: string;
  preset: string;
  base_url: string;
  is_local: boolean;
  has_key: boolean;
}

export interface PublicAgent {
  id: string;
  name: string;
}

export interface ModelEntry {
  id: string;
  name?: string | null;
  owned_by?: string | null;
  context_length?: number | null;
}

export interface AgentModelEntry {
  id: string;
  label?: string | null;
}

export const AGENT_EFFORT_LEVELS: Record<string, string[]> = {
  agy: ["none", "low", "medium", "high", "xhigh", "max"],
  claude: ["low", "medium", "high", "max"],
  codex: ["low", "medium", "high", "xhigh"],
  pi: ["off", "minimal", "low", "medium", "high", "xhigh", "max"],
  opencode: [],
};

export interface SearchResult {
  id: string;
  title: string;
  channel: string;
  duration_secs: number | null;
  duration_label: string;
  description?: string | null;
  url: string;
  thumbnail_url: string;
}

export interface Citation {
  video_id: string;
  title: string;
  start_secs: number;
  label: string;
}

export interface ChatTurn {
  role: "user" | "assistant";
  content: string;
  citations?: Citation[];
  reusedSession?: boolean;
}

export interface AnswerPayload {
  answer: string;
  citations: Citation[];
  reused_session?: boolean;
  session_id?: string | null;
}

export interface ConnectResult {
  provider: PublicProvider;
  models: ModelEntry[];
}

export interface ChatSession {
  id: string;
  project_id: string;
  title: string;
  created_at: number;
  updated_at: number;
}

export interface TranscriptSearchHit {
  video_id: string;
  video_title: string;
  start_secs: number;
  end_secs: number;
  text: string;
}

export interface VideoMeta {
  note: string;
  tags: string[];
}

export interface BootstrapPayload {
  projects: Project[];
  active_project_id: string;
  videos: Video[];
  chat_messages: ChatTurn[];
  providers: PublicProvider[];
  agents: PublicAgent[];
  default_provider: string | null;
  default_model: string | null;
  default_agent: string | null;
  remember_chat: boolean;
  embedding_provider: string | null;
  embedding_model: string | null;
  agent_models: Record<string, string>;
  agent_efforts: Record<string, string>;
  chat_sessions: ChatSession[];
  data_dir: string;
}

export interface PresetMeta {
  id: string;
  name: string;
  note: string;
  defaultUrl: string;
  keyUrl?: string;
  keyOptional?: boolean;
  needsUrl?: boolean;
}

export const PROVIDER_PRESETS: PresetMeta[] = [
  {
    id: "openrouter",
    name: "OpenRouter",
    note: "Access hundreds of models with one key",
    defaultUrl: "https://openrouter.ai/api/v1",
    keyUrl: "https://openrouter.ai/keys",
  },
  {
    id: "openai",
    name: "OpenAI",
    note: "GPT models from OpenAI",
    defaultUrl: "https://api.openai.com/v1",
    keyUrl: "https://platform.openai.com/api-keys",
  },
  {
    id: "anthropic",
    name: "Anthropic",
    note: "Claude models from Anthropic",
    defaultUrl: "https://api.anthropic.com/v1",
    keyUrl: "https://console.anthropic.com/settings/keys",
  },
  {
    id: "gemini",
    name: "Google Gemini",
    note: "Gemini models from Google AI Studio",
    defaultUrl: "https://generativelanguage.googleapis.com/v1beta/openai",
    keyUrl: "https://aistudio.google.com/apikey",
  },
  {
    id: "groq",
    name: "Groq",
    note: "Ultra-fast open models",
    defaultUrl: "https://api.groq.com/openai/v1",
    keyUrl: "https://console.groq.com/keys",
  },
  {
    id: "deepseek",
    name: "DeepSeek",
    note: "DeepSeek chat & reasoning models",
    defaultUrl: "https://api.deepseek.com/v1",
    keyUrl: "https://platform.deepseek.com/api_keys",
  },
  {
    id: "ollama",
    name: "Ollama (local)",
    note: "Run models privately on your computer",
    defaultUrl: "http://localhost:11434/v1",
    keyOptional: true,
    needsUrl: true,
  },
  {
    id: "custom",
    name: "Custom endpoint",
    note: "Any OpenAI-compatible server",
    defaultUrl: "http://localhost:8000/v1",
    needsUrl: true,
    keyOptional: true,
  },
];

export const LANGUAGES = [
  { code: "en", label: "English" },
  { code: "pt", label: "Portuguese" },
  { code: "es", label: "Spanish" },
  { code: "fr", label: "French" },
  { code: "de", label: "German" },
  { code: "it", label: "Italian" },
  { code: "ja", label: "Japanese" },
  { code: "ko", label: "Korean" },
  { code: "zh", label: "Chinese" },
];

export function isLocalUrl(raw: string): boolean {
  const s = raw.trim().toLowerCase();
  if (!s) return false;
  try {
    const parsed = new URL(s.includes("://") ? s : `http://${s}`);
    const host = parsed.hostname;
    return host === "localhost" || host === "127.0.0.1" || host === "::1" || host === "[::1]";
  } catch {
    return false;
  }
}

export function formatDuration(secs: number | null | undefined): string {
  if (!secs || secs <= 0) return "0:00";
  const total = Math.floor(secs);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  return `${m}:${String(s).padStart(2, "0")}`;
}

export function humanizeError(raw: string): string {
  const msg = String(raw || "Something went wrong.");
  const lower = msg.toLowerCase();
  if (
    lower.includes("no captions") ||
    lower.includes("nocaptions") ||
    lower.includes("no caption tracks") ||
    lower.includes("subtitles are disabled")
  ) {
    return "This video doesn't have captions available in the selected languages.";
  }
  if (lower.includes("missing api key") || lower.includes("missingapikey")) {
    return "Please enter an API key to connect this service.";
  }
  if (lower.includes("401") || lower.includes("unauthorized") || lower.includes("invalid api key")) {
    return "The API key was rejected. Double-check it and try again.";
  }
  if (lower.includes("oauth") || lower.includes("failed to authenticate") || lower.includes("session expired")) {
    return "Your local agent session expired. Sign in again in the terminal or switch to another agent or service in Settings.";
  }
  if (lower.includes("timeout") || lower.includes("timed out")) {
    return "The request took too long. Please try again.";
  }
  if (lower.includes("connection refused")) {
    return "Could not reach the server. Check that it is running.";
  }
  return msg;
}
