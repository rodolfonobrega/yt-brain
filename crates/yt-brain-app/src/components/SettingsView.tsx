import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  ChevronDown,
  Copy,
  ExternalLink,
  FolderOpen,
  Loader2,
  Monitor,
  Moon,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Sparkles,
  Sun,
  Trash2,
  X,
} from "lucide-react";
import { ThemePref } from "../theme";
import {
  AGENT_EFFORT_LEVELS,
  AgentModelEntry,
  BootstrapPayload,
  ConnectResult,
  ModelEntry,
  PROVIDER_PRESETS,
  PresetMeta,
  PublicProvider,
  humanizeError,
  isLocalUrl,
} from "../types";

type SettingsSection = "ai" | "appearance" | "storage";

interface SettingsViewProps {
  data: BootstrapPayload;
  themePref: ThemePref;
  onThemeChange: (next: ThemePref) => void;
  onRefresh: () => Promise<void>;
  onToast: (msg: string, isError?: boolean) => void;
}

export function SettingsView({
  data,
  themePref,
  onThemeChange,
  onRefresh,
  onToast,
}: SettingsViewProps) {
  const [section, setSection] = useState<SettingsSection>("ai");
  const [mode, setMode] = useState<"agent" | "cloud">(() =>
    data.default_provider ? "cloud" : data.agents.length > 0 ? "agent" : "cloud",
  );
  const [selectedAgent, setSelectedAgent] = useState<string>(
    data.default_agent ?? data.agents[0]?.id ?? "",
  );
  const [rememberChat, setRememberChat] = useState<boolean>(data.remember_chat);
  const [embedProviderId, setEmbedProviderId] = useState<string>(data.embedding_provider ?? "");
  const [embedModel, setEmbedModel] = useState<string>(data.embedding_model ?? "");
  const [savingEmbed, setSavingEmbed] = useState(false);
  const [indexingEmbed, setIndexingEmbed] = useState(false);
  const [backingUp, setBackingUp] = useState(false);
  const [restorePath, setRestorePath] = useState("");
  const [restoring, setRestoring] = useState(false);
  const [agentModelDraft, setAgentModelDraft] = useState(
    data.agent_models[data.default_agent ?? data.agents[0]?.id ?? ""] ?? "",
  );
  const [savingAgentModel, setSavingAgentModel] = useState(false);
  const [agentModelsById, setAgentModelsById] = useState<Record<string, AgentModelEntry[]>>({});
  const [loadingAgentModelsId, setLoadingAgentModelsId] = useState<string | null>(null);
  const attemptedAgentModelsRef = useRef<Set<string>>(new Set());
  const [savingAgentEffort, setSavingAgentEffort] = useState(false);

  // Add / Edit cloud provider form
  const [formOpen, setFormOpen] = useState<boolean>(
    data.providers.length === 0 && !data.default_provider && data.agents.length === 0,
  );
  const [editingId, setEditingId] = useState<string | null>(null);
  const [preset, setPreset] = useState<PresetMeta>(PROVIDER_PRESETS[0]);
  const [customName, setCustomName] = useState("");
  const [apiKey, setApiKey] = useState("");
  const [customUrl, setCustomUrl] = useState("");
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [connectError, setConnectError] = useState<string | null>(null);

  // Live models cache + attempt guard (prevents infinite retry loops on failure)
  const [activeProviderId, setActiveProviderId] = useState<string>(
    data.default_provider ?? data.providers[0]?.id ?? "",
  );
  const [modelsByProvider, setModelsByProvider] = useState<Record<string, ModelEntry[]>>({});
  const [modelErrorByProvider, setModelErrorByProvider] = useState<Record<string, string>>({});
  const [loadingModelsId, setLoadingModelsId] = useState<string | null>(null);
  const attemptedModelsRef = useRef<Set<string>>(new Set());
  const [modelSearch, setModelSearch] = useState("");
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [savingPref, setSavingPref] = useState(false);
  const [rescanning, setRescanning] = useState(false);

  // Keep local state synced when bootstrap data updates
  useEffect(() => {
    setRememberChat(data.remember_chat);
    if (data.default_provider) {
      setMode("cloud");
      setActiveProviderId(data.default_provider);
    } else if (data.default_agent) {
      setMode("agent");
      setSelectedAgent(data.default_agent);
      setAgentModelDraft(data.agent_models[data.default_agent] ?? "");
    } else if (data.agents.length > 0 && data.providers.length === 0) {
      setMode("agent");
      setSelectedAgent((prev) => prev || data.agents[0].id);
    }
  }, [data.default_provider, data.default_agent, data.remember_chat, data.agents, data.providers.length, data.agent_models]);

  const fetchAgentModelsFor = useCallback(async (agentId: string, manual = false) => {
    if (!agentId) return;
    if (manual) attemptedAgentModelsRef.current.add(agentId);
    setLoadingAgentModelsId(agentId);
    try {
      const list = await invoke<AgentModelEntry[]>("list_agent_models", { agentId });
      setAgentModelsById((prev) => ({ ...prev, [agentId]: list }));
      if (manual && list.length === 0) {
        onToast("This agent does not expose a live model list — enter a model ID manually.");
      }
    } catch (err) {
      if (manual) {
        onToast(humanizeError(String(err)), true);
      }
    } finally {
      setLoadingAgentModelsId(null);
    }
  }, [onToast]);

  const activeAgentId = data.default_agent ?? selectedAgent ?? data.agents[0]?.id ?? "";

  useEffect(() => {
    if (
      section === "ai" &&
      mode === "agent" &&
      activeAgentId &&
      !agentModelsById[activeAgentId] &&
      !attemptedAgentModelsRef.current.has(activeAgentId) &&
      loadingAgentModelsId !== activeAgentId
    ) {
      attemptedAgentModelsRef.current.add(activeAgentId);
      void fetchAgentModelsFor(activeAgentId, false);
    }
  }, [section, mode, activeAgentId, agentModelsById, loadingAgentModelsId, fetchAgentModelsFor]);

  const fetchModelsFor = useCallback(
    async (providerId: string, manual = false): Promise<ModelEntry[]> => {
      if (manual) {
        attemptedModelsRef.current.add(providerId);
        setModelErrorByProvider((prev) => {
          const next = { ...prev };
          delete next[providerId];
          return next;
        });
      }
      setLoadingModelsId(providerId);
      setConnectError(null);
      try {
        const list = await invoke<ModelEntry[]>("load_provider_models", { providerId });
        setModelsByProvider((prev) => ({ ...prev, [providerId]: list }));
        setModelErrorByProvider((prev) => {
          const next = { ...prev };
          delete next[providerId];
          return next;
        });
        return list;
      } catch (err) {
        const msg = humanizeError(String(err));
        setModelErrorByProvider((prev) => ({ ...prev, [providerId]: msg }));
        if (manual) {
          onToast(msg, true);
        }
        return [];
      } finally {
        setLoadingModelsId(null);
      }
    },
    [onToast],
  );

  // Auto-load models at most once per provider when viewing AI & Models in cloud mode
  useEffect(() => {
    if (
      section === "ai" &&
      mode === "cloud" &&
      activeProviderId &&
      !modelsByProvider[activeProviderId] &&
      !attemptedModelsRef.current.has(activeProviderId) &&
      loadingModelsId !== activeProviderId &&
      data.providers.some((p) => p.id === activeProviderId)
    ) {
      attemptedModelsRef.current.add(activeProviderId);
      void fetchModelsFor(activeProviderId, false);
    }
  }, [section, mode, activeProviderId, modelsByProvider, loadingModelsId, data.providers, fetchModelsFor]);

  const activeModels = modelsByProvider[activeProviderId] ?? [];
  const matchingModels = useMemo(() => {
    const q = modelSearch.trim().toLowerCase();
    return q
      ? activeModels.filter(
          (m) =>
            m.id.toLowerCase().includes(q) || (m.name ?? "").toLowerCase().includes(q),
        )
      : activeModels;
  }, [activeModels, modelSearch]);
  const visibleModels = useMemo(() => matchingModels.slice(0, 60), [matchingModels]);

  const effectiveKeyOptional = useMemo(() => {
    if (editingId) return true; // blank keeps existing saved key
    if (preset.id === "ollama") return true;
    if (preset.id === "custom") {
      return isLocalUrl(customUrl || preset.defaultUrl);
    }
    return false;
  }, [editingId, preset, customUrl]);

  function openAddForm() {
    setEditingId(null);
    setPreset(PROVIDER_PRESETS[0]);
    setCustomName("");
    setApiKey("");
    setCustomUrl("");
    setShowAdvanced(false);
    setConnectError(null);
    setFormOpen(true);
  }

  function openEditForm(p: PublicProvider) {
    const matched =
      PROVIDER_PRESETS.find((item) => item.id === p.preset) ?? PROVIDER_PRESETS[0];
    setEditingId(p.id);
    setPreset(matched);
    setCustomName(p.name);
    setApiKey("");
    setCustomUrl(p.base_url);
    setShowAdvanced(matched.needsUrl ?? p.base_url !== matched.defaultUrl);
    setConnectError(null);
    setFormOpen(true);
  }

  async function handleConnectProvider(e: React.FormEvent) {
    e.preventDefault();
    setConnectError(null);
    if (!effectiveKeyOptional && !apiKey.trim()) {
      setConnectError(`Paste your ${preset.name} API key to continue.`);
      return;
    }
    const displayName =
      preset.id === "custom" && customName.trim()
        ? customName.trim()
        : editingId && customName.trim()
          ? customName.trim()
          : preset.name;

    setConnecting(true);
    try {
      const res = await invoke<ConnectResult>("connect_provider", {
        preset: preset.id,
        name: displayName,
        baseUrl: customUrl.trim() || null,
        apiKey: apiKey.trim() || null,
        existingId: editingId,
      });
      attemptedModelsRef.current.add(res.provider.id);
      setModelsByProvider((prev) => ({ ...prev, [res.provider.id]: res.models }));
      setModelErrorByProvider((prev) => {
        const next = { ...prev };
        delete next[res.provider.id];
        return next;
      });
      setActiveProviderId(res.provider.id);
      setApiKey("");
      setCustomUrl("");
      setCustomName("");
      setEditingId(null);
      setFormOpen(false);
      setMode("cloud");
      await onRefresh();
      onToast(`${res.provider.name} connected (${res.models.length} models)`);
    } catch (err) {
      setConnectError(humanizeError(String(err)));
    } finally {
      setConnecting(false);
    }
  }

  async function handleSaveAgentDefault(agentId: string) {
    setSavingPref(true);
    try {
      setSelectedAgent(agentId);
      setMode("agent");
      await invoke("save_preferences", {
        mode: "agent",
        agentId,
        providerId: null,
        model: null,
        rememberChat,
      });
      await onRefresh();
      onToast("Default AI updated");
    } catch (err) {
      onToast(humanizeError(String(err)), true);
    } finally {
      setSavingPref(false);
    }
  }

  async function handleActivateCloudProvider(providerId: string, model?: string | null) {
    setSavingPref(true);
    try {
      setActiveProviderId(providerId);
      setMode("cloud");
      let resolvedModel = model ?? null;
      if (!resolvedModel) {
        const cached = modelsByProvider[providerId];
        if (cached && cached.length > 0) {
          resolvedModel = cached[0].id;
        } else {
          const loaded = await fetchModelsFor(providerId, false);
          resolvedModel = loaded[0]?.id ?? null;
        }
      }
      if (!resolvedModel) {
        onToast("Could not load any models for this service. Check your connection or key.", true);
        return;
      }
      await invoke("save_preferences", {
        mode: "cloud",
        agentId: null,
        providerId,
        model: resolvedModel,
        rememberChat,
      });
      await onRefresh();
      if (model) {
        onToast("Default model saved");
      }
    } catch (err) {
      onToast(humanizeError(String(err)), true);
    } finally {
      setSavingPref(false);
    }
  }

  async function handleRemoveProvider(id: string) {
    try {
      await invoke("remove_provider", { id });
      setConfirmDeleteId(null);
      attemptedModelsRef.current.delete(id);
      setModelErrorByProvider((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      setModelsByProvider((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      if (activeProviderId === id) {
        const remaining = data.providers.filter((p) => p.id !== id);
        setActiveProviderId(remaining[0]?.id ?? "");
      }
      await onRefresh();
      onToast("Service removed");
    } catch (err) {
      onToast(humanizeError(String(err)), true);
    }
  }

  async function handleSaveEmbedding() {
    setSavingEmbed(true);
    try {
      await invoke("save_embedding_preferences", {
        providerId: embedProviderId || null,
        model: embedModel.trim() || null,
      });
      await onRefresh();
      onToast(
        embedProviderId && embedModel.trim()
          ? "Embedding settings saved"
          : "Using fast local text search (FTS5)",
      );
    } catch (err) {
      onToast(humanizeError(String(err)), true);
    } finally {
      setSavingEmbed(false);
    }
  }

  async function handleIndexEmbeddings() {
    setIndexingEmbed(true);
    try {
      const count = await invoke<number>("index_project_embeddings", {
        projectId: data.active_project_id,
      });
      onToast(`Indexed ${count} new transcript ${count === 1 ? "chunk" : "chunks"}`);
    } catch (err) {
      onToast(humanizeError(String(err)), true);
    } finally {
      setIndexingEmbed(false);
    }
  }

  async function handleBackupDatabase() {
    setBackingUp(true);
    try {
      const path = await invoke<string>("export_library_backup");
      onToast(`Backup saved to ${path}`);
    } catch (err) {
      onToast(humanizeError(String(err)), true);
    } finally {
      setBackingUp(false);
    }
  }

  async function handleRestoreDatabase() {
    const clean = restorePath.trim();
    if (!clean || restoring) return;
    setRestoring(true);
    try {
      await invoke("restore_library_backup", { backupPath: clean });
      setRestorePath("");
      await onRefresh();
      onToast("Library restored from backup");
    } catch (err) {
      onToast(humanizeError(String(err)), true);
    } finally {
      setRestoring(false);
    }
  }

  async function handleSaveAgentModel(overrideValue?: string) {
    const activeId = data.default_agent ?? selectedAgent ?? data.agents[0]?.id;
    if (!activeId || savingAgentModel) return;
    const valueToSave = overrideValue !== undefined ? overrideValue : agentModelDraft;
    setSavingAgentModel(true);
    try {
      await invoke("save_agent_model", {
        agentId: activeId,
        model: valueToSave.trim() || null,
      });
      await onRefresh();
      onToast(valueToSave.trim() ? "Agent model saved" : "Using agent default model");
    } catch (err) {
      onToast(humanizeError(String(err)), true);
    } finally {
      setSavingAgentModel(false);
    }
  }

  async function handleSaveAgentEffort(effort: string) {
    const activeId = data.default_agent ?? selectedAgent ?? data.agents[0]?.id;
    if (!activeId || savingAgentEffort) return;
    setSavingAgentEffort(true);
    try {
      await invoke("save_agent_effort", {
        agentId: activeId,
        effort: effort.trim() || null,
      });
      await onRefresh();
      onToast(effort ? `Reasoning effort: ${effort}` : "Using agent default effort");
    } catch (err) {
      onToast(humanizeError(String(err)), true);
    } finally {
      setSavingAgentEffort(false);
    }
  }

  async function handleToggleRemember(next: boolean) {
    const prev = rememberChat;
    setRememberChat(next);
    try {
      await invoke("save_preferences", {
        mode: "keep",
        agentId: null,
        providerId: null,
        model: null,
        rememberChat: next,
      });
      await onRefresh();
    } catch (err) {
      setRememberChat(prev);
      onToast(humanizeError(String(err)), true);
    }
  }

  async function handleRescanAgents() {
    setRescanning(true);
    try {
      await onRefresh();
      onToast("Agents refreshed");
    } finally {
      setRescanning(false);
    }
  }

  async function handleOpenDataDir() {
    try {
      await invoke("open_data_dir");
    } catch (err) {
      onToast(humanizeError(String(err)), true);
    }
  }

  async function handleCopyPath() {
    try {
      await navigator.clipboard.writeText(data.data_dir);
      onToast("Path copied");
    } catch {
      onToast("Could not copy path", true);
    }
  }

  async function openExternal(url: string) {
    try {
      await invoke("open_external_url", { url });
    } catch {
      /* ignore */
    }
  }

  const navItems: { id: SettingsSection; label: string; icon: React.ReactNode }[] = [
    { id: "ai", label: "AI & Models", icon: <Sparkles size={15} /> },
    { id: "appearance", label: "Appearance", icon: <Sun size={15} /> },
    { id: "storage", label: "Storage", icon: <FolderOpen size={15} /> },
  ];

  return (
    <div className="flex h-full min-h-0">
      {/* Master rail */}
      <aside className="w-[196px] shrink-0 border-r border-[var(--border-subtle)] px-3.5 py-7">
        <h2 className="px-2.5 text-[11.5px] font-medium text-[var(--fg-muted)] mb-3">
          Settings
        </h2>
        <nav className="space-y-0.5">
          {navItems.map((item) => {
            const active = section === item.id;
            return (
              <button
                key={item.id}
                onClick={() => setSection(item.id)}
                className={`w-full flex items-center gap-2.5 px-2.5 h-8 rounded-md text-[13px] transition-colors cursor-pointer ${
                  active
                    ? "bg-[var(--bg-active)] text-[var(--fg-primary)] font-medium"
                    : "text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)]"
                }`}
              >
                <span className={active ? "text-[var(--fg-primary)]" : "text-[var(--fg-muted)]"}>
                  {item.icon}
                </span>
                {item.label}
              </button>
            );
          })}
        </nav>
      </aside>

      {/* Detail pane */}
      <div className="flex-1 overflow-y-auto px-10 py-6">
        <div className="max-w-[620px]">
          {section === "ai" && (
            <>
              <header className="mb-5">
                <h1 className="text-[21px] font-semibold tracking-[-0.02em] text-[var(--fg-primary)]">
                  AI & Models
                </h1>
                <p className="mt-1 text-[13px] text-[var(--fg-secondary)]">
                  Choose how yt-brain answers questions about your videos.
                </p>
              </header>

              {/* Choice cards */}
              <div className="space-y-2 mb-5">
                <button
                  type="button"
                  onClick={() => {
                    if (data.agents.length > 0) {
                      void handleSaveAgentDefault(selectedAgent || data.agents[0].id);
                    } else {
                      setMode("agent");
                    }
                  }}
                  className={`w-full text-left rounded-xl px-4 py-3.5 transition-colors cursor-pointer ${
                    mode === "agent"
                      ? "bg-[var(--bg-card-selected)] ring-1 ring-[var(--accent-ring)]"
                      : "bg-[var(--bg-surface)] hover:bg-[var(--bg-surface-hover)] ring-1 ring-[var(--border-subtle)]"
                  }`}
                >
                  <div className="flex items-start gap-3">
                    <span
                      className={`mt-0.5 w-4 h-4 rounded-full flex items-center justify-center shrink-0 ring-1 ${
                        mode === "agent"
                          ? "bg-[var(--accent)] ring-[var(--accent)]"
                          : "bg-transparent ring-[var(--border-strong)]"
                      }`}
                    >
                      {mode === "agent" && <span className="w-1.5 h-1.5 rounded-full bg-white" />}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[14px] font-medium text-[var(--fg-primary)]">
                          Use a local agent
                        </span>
                        <div className="flex items-center gap-2">
                          <span className="text-[12px] text-[var(--fg-muted)] tabular-nums">
                            {data.agents.length > 0
                              ? `${data.agents.length} detected`
                              : "None found"}
                          </span>
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleRescanAgents();
                            }}
                            disabled={rescanning}
                            title="Re-scan installed agents"
                            aria-label="Re-scan installed agents"
                            className="h-6 px-2 rounded-md bg-[var(--bg-canvas)] hover:bg-[var(--bg-active)] text-[11.5px] text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] ring-1 ring-[var(--border-subtle)] flex items-center gap-1 cursor-pointer"
                          >
                            <RefreshCw size={11} className={rescanning ? "animate-spin" : ""} />
                            Re-scan
                          </button>
                        </div>
                      </div>
                      <p className="mt-0.5 text-[12.5px] text-[var(--fg-secondary)]">
                        No API key needed. Uses assistants already installed on your computer.
                      </p>
                      {mode === "agent" && data.agents.length > 0 && (
                        <div className="pt-3 space-y-2.5" onClick={(e) => e.stopPropagation()}>
                          <div className="flex flex-wrap gap-1.5">
                            {data.agents.map((a) => {
                              const active =
                                (data.default_agent ?? data.agents[0].id) === a.id &&
                                !data.default_provider;
                              return (
                                <button
                                  key={a.id}
                                  type="button"
                                  disabled={savingPref}
                                  onClick={() => {
                                    setAgentModelDraft(data.agent_models[a.id] ?? "");
                                    void handleSaveAgentDefault(a.id);
                                  }}
                                  className={`h-8 px-3 rounded-lg text-[12.5px] flex items-center gap-2 transition-colors cursor-pointer ${
                                    active
                                      ? "bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] font-medium"
                                      : "bg-[var(--bg-canvas)] text-[var(--fg-body)] ring-1 ring-[var(--border-subtle)] hover:bg-[var(--bg-active)]"
                                  }`}
                                >
                                  <span
                                    className={`w-1.5 h-1.5 rounded-full ${
                                      active ? "bg-[var(--bg-canvas)]" : "bg-[var(--success)]"
                                    }`}
                                  />
                                  {a.name}
                                </button>
                              );
                            })}
                          </div>
                          {(() => {
                            const currentId = data.default_agent ?? data.agents[0].id;
                            const liveList = agentModelsById[currentId] ?? [];
                            const efforts = AGENT_EFFORT_LEVELS[currentId] ?? [];
                            const currentEffort = data.agent_efforts[currentId] ?? "";
                            const isLoadingList = loadingAgentModelsId === currentId;
                            return (
                              <div className="flex flex-wrap items-center gap-2">
                                {liveList.length > 0 ? (
                                  <select
                                    aria-label="Agent model"
                                    value={data.agent_models[currentId] ?? ""}
                                    disabled={savingAgentModel}
                                    onChange={(e) => {
                                      setAgentModelDraft(e.target.value);
                                      void handleSaveAgentModel(e.target.value);
                                    }}
                                    className="flex-1 min-w-[200px] h-8 px-2.5 rounded-lg bg-[var(--bg-canvas)] text-[12px] text-[var(--fg-primary)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)] cursor-pointer"
                                  >
                                    <option value="">Agent default model</option>
                                    {liveList.map((m) => (
                                      <option key={m.id} value={m.id}>
                                        {m.label ? `${m.label} (${m.id})` : m.id}
                                      </option>
                                    ))}
                                  </select>
                                ) : (
                                  <div className="flex-1 min-w-[200px] flex items-center gap-1.5">
                                    <input
                                      type="text"
                                      value={agentModelDraft}
                                      onChange={(e) => setAgentModelDraft(e.target.value)}
                                      placeholder={
                                        isLoadingList
                                          ? "Loading models…"
                                          : "Model override (optional, e.g. sonnet)"
                                      }
                                      className="flex-1 h-8 px-2.5 rounded-lg bg-[var(--bg-canvas)] text-[12px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                                    />
                                    <button
                                      type="button"
                                      disabled={savingAgentModel}
                                      onClick={() => void handleSaveAgentModel()}
                                      className="h-8 px-2.5 rounded-lg bg-[var(--bg-canvas)] hover:bg-[var(--bg-active)] text-[12px] text-[var(--fg-primary)] ring-1 ring-[var(--border-default)] disabled:opacity-50 cursor-pointer"
                                    >
                                      {savingAgentModel ? "…" : "Save"}
                                    </button>
                                  </div>
                                )}
                                <button
                                  type="button"
                                  disabled={isLoadingList}
                                  title="Refresh models from CLI"
                                  aria-label="Refresh models from CLI"
                                  onClick={() => void fetchAgentModelsFor(currentId, true)}
                                  className="h-8 w-8 rounded-lg bg-[var(--bg-canvas)] hover:bg-[var(--bg-active)] text-[var(--fg-secondary)] ring-1 ring-[var(--border-default)] flex items-center justify-center shrink-0 cursor-pointer"
                                >
                                  <RefreshCw size={12} className={isLoadingList ? "animate-spin" : ""} />
                                </button>
                                {efforts.length > 0 && (
                                  <select
                                    aria-label="Reasoning effort"
                                    value={currentEffort}
                                    disabled={savingAgentEffort}
                                    onChange={(e) => void handleSaveAgentEffort(e.target.value)}
                                    className="h-8 px-2.5 rounded-lg bg-[var(--bg-canvas)] text-[12px] text-[var(--fg-primary)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)] cursor-pointer"
                                  >
                                    <option value="">Default effort</option>
                                    {efforts.map((lvl) => (
                                      <option key={lvl} value={lvl}>
                                        Effort: {lvl}
                                      </option>
                                    ))}
                                  </select>
                                )}
                              </div>
                            );
                          })()}
                        </div>
                      )}
                    </div>
                  </div>
                </button>

                <button
                  type="button"
                  onClick={() => {
                    if (data.providers.length > 0) {
                      const target = activeProviderId || data.providers[0].id;
                      void handleActivateCloudProvider(target, data.default_model);
                    } else {
                      setMode("cloud");
                      openAddForm();
                    }
                  }}
                  className={`w-full text-left rounded-xl px-4 py-3.5 transition-colors cursor-pointer ${
                    mode === "cloud"
                      ? "bg-[var(--bg-card-selected)] ring-1 ring-[var(--accent-ring)]"
                      : "bg-[var(--bg-surface)] hover:bg-[var(--bg-surface-hover)] ring-1 ring-[var(--border-subtle)]"
                  }`}
                >
                  <div className="flex items-start gap-3">
                    <span
                      className={`mt-0.5 w-4 h-4 rounded-full flex items-center justify-center shrink-0 ring-1 ${
                        mode === "cloud"
                          ? "bg-[var(--accent)] ring-[var(--accent)]"
                          : "bg-transparent ring-[var(--border-strong)]"
                      }`}
                    >
                      {mode === "cloud" && <span className="w-1.5 h-1.5 rounded-full bg-white" />}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[14px] font-medium text-[var(--fg-primary)]">
                          Connect a service
                        </span>
                        {data.providers.length > 0 && (
                          <span className="text-[12px] text-[var(--fg-muted)] tabular-nums">
                            {data.providers.length} saved
                          </span>
                        )}
                      </div>
                      <p className="mt-0.5 text-[12.5px] text-[var(--fg-secondary)]">
                        OpenRouter, OpenAI, Anthropic, Google Gemini, Groq, DeepSeek, or Ollama.
                      </p>
                    </div>
                  </div>
                </button>
              </div>

              {/* Cloud services section */}
              {mode === "cloud" && (
                <div className="space-y-6">
                  {data.providers.length > 0 && (
                    <div>
                      <div className="flex items-center justify-between mb-2.5">
                        <h3 className="text-[12.5px] font-medium text-[var(--fg-secondary)]">
                          Saved services
                        </h3>
                        {!formOpen && (
                          <button
                            onClick={openAddForm}
                            className="flex items-center gap-1 text-[12.5px] text-[var(--fg-body)] hover:text-[var(--fg-primary)] cursor-pointer"
                          >
                            <Plus size={14} /> Add service
                          </button>
                        )}
                      </div>

                      <div className="divide-y divide-[var(--border-subtle)] border-y border-[var(--border-subtle)]">
                        {data.providers.map((p) => {
                          const isDefault = data.default_provider === p.id;
                          const isSelected = activeProviderId === p.id;
                          return (
                            <div
                              key={p.id}
                              className="py-3 flex items-center justify-between gap-3"
                            >
                              <button
                                onClick={() => {
                                  setActiveProviderId(p.id);
                                  if (!modelsByProvider[p.id]) {
                                    void fetchModelsFor(p.id, true);
                                  }
                                }}
                                className="flex items-center gap-3 text-left min-w-0 flex-1 cursor-pointer"
                              >
                                <span
                                  className={`w-2 h-2 rounded-full shrink-0 ${
                                    isDefault ? "bg-[var(--success)]" : "bg-[var(--fg-faint)]"
                                  }`}
                                />
                                <div className="min-w-0">
                                  <div className="text-[13.5px] font-medium text-[var(--fg-primary)] truncate">
                                    {p.name}
                                  </div>
                                  <div className="text-[12px] text-[var(--fg-muted)] truncate">
                                    {p.is_local ? "Local server" : "Connected"}
                                    {isDefault && data.default_model
                                      ? ` · ${data.default_model}`
                                      : ""}
                                  </div>
                                </div>
                              </button>

                              <div className="flex items-center gap-1.5 shrink-0">
                                {confirmDeleteId === p.id ? (
                                  <>
                                    <button
                                      onClick={() => void handleRemoveProvider(p.id)}
                                      className="h-7 px-2.5 rounded-md text-[12px] font-medium bg-[var(--danger-soft)] text-[var(--danger)] hover:bg-[var(--danger-soft)] cursor-pointer"
                                    >
                                      Remove
                                    </button>
                                    <button
                                      onClick={() => setConfirmDeleteId(null)}
                                      className="h-7 px-2 rounded-md text-[12px] text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] cursor-pointer"
                                    >
                                      Cancel
                                    </button>
                                  </>
                                ) : (
                                  <>
                                    <button
                                      onClick={() => {
                                        setActiveProviderId(p.id);
                                        void fetchModelsFor(p.id, true);
                                      }}
                                      className={`h-7 px-2.5 rounded-md text-[12px] transition-colors cursor-pointer ${
                                        isSelected
                                          ? "bg-[var(--bg-active)] text-[var(--fg-primary)]"
                                          : "text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)]"
                                      }`}
                                    >
                                      {loadingModelsId === p.id ? "Loading…" : "Models"}
                                    </button>
                                    <button
                                      onClick={() => openEditForm(p)}
                                      aria-label={`Edit ${p.name}`}
                                      title="Edit service"
                                      className="h-7 w-7 flex items-center justify-center rounded-md text-[var(--fg-muted)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)] transition-colors cursor-pointer"
                                    >
                                      <Pencil size={13} />
                                    </button>
                                    <button
                                      onClick={() => setConfirmDeleteId(p.id)}
                                      aria-label={`Remove ${p.name}`}
                                      title="Remove service"
                                      className="h-7 w-7 flex items-center justify-center rounded-md text-[var(--fg-muted)] hover:text-[var(--danger)] hover:bg-[var(--danger-soft)] transition-colors cursor-pointer"
                                    >
                                      <Trash2 size={13} />
                                    </button>
                                  </>
                                )}
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    </div>
                  )}

                  {/* Guided add / edit service form */}
                  {formOpen && (
                    <form
                      onSubmit={handleConnectProvider}
                      className="rounded-xl bg-[var(--bg-surface)] ring-1 ring-[var(--border-default)] p-4 space-y-3"
                    >
                      {(editingId || data.providers.length > 0) && (
                        <div className="flex items-center justify-between">
                          <h3 className="text-[13.5px] font-medium text-[var(--fg-primary)]">
                            {editingId ? `Edit ${customName || preset.name}` : "Add a service"}
                          </h3>
                          <button
                            type="button"
                            onClick={() => {
                              setFormOpen(false);
                              setEditingId(null);
                              setConnectError(null);
                            }}
                            className="text-[12px] text-[var(--fg-muted)] hover:text-[var(--fg-body)] cursor-pointer"
                          >
                            Cancel
                          </button>
                        </div>
                      )}

                      {!editingId && (
                        <div>
                          <label className="block text-[12px] text-[var(--fg-secondary)] mb-1.5">
                            1. Pick a service
                          </label>
                          <div className="grid grid-cols-2 gap-1.5">
                            {PROVIDER_PRESETS.map((item) => {
                              const selected = preset.id === item.id;
                              return (
                                <button
                                  type="button"
                                  key={item.id}
                                  onClick={() => {
                                    setPreset(item);
                                    setConnectError(null);
                                    setShowAdvanced(false);
                                    setCustomUrl(item.needsUrl ? item.defaultUrl : "");
                                    if (item.id !== "custom") setCustomName("");
                                  }}
                                  className={`text-left px-2.5 py-1.5 rounded-lg transition-colors cursor-pointer ${
                                    selected
                                      ? "bg-[var(--bg-active)] ring-1 ring-[var(--accent-ring)] text-[var(--fg-primary)]"
                                      : "bg-[var(--bg-subtle)] hover:bg-[var(--bg-subtle)] text-[var(--fg-body)]"
                                  }`}
                                >
                                  <div className="text-[12.5px] font-medium leading-tight">{item.name}</div>
                                  <div className="text-[11px] text-[var(--fg-muted)] truncate mt-0.5">
                                    {item.note}
                                  </div>
                                </button>
                              );
                            })}
                          </div>
                        </div>
                      )}

                      {(preset.id === "custom" || editingId) && (
                        <div>
                          <label className="block text-[12px] text-[var(--fg-secondary)] mb-1.5">
                            Display name
                          </label>
                          <input
                            type="text"
                            value={customName}
                            onChange={(e) => setCustomName(e.target.value)}
                            placeholder={preset.name}
                            className="w-full h-9 px-3 rounded-lg bg-[var(--bg-canvas)] text-[13px] text-[var(--fg-primary)] placeholder-[var(--fg-faint)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                          />
                        </div>
                      )}

                      <div>
                        <div className="flex items-center justify-between mb-1.5">
                          <label className="text-[12px] text-[var(--fg-secondary)]">
                            {editingId ? "New API key (leave blank to keep current)" : `2. API key${effectiveKeyOptional ? " (optional)" : ""}`}
                          </label>
                          {preset.keyUrl && (
                            <button
                              type="button"
                              onClick={() => void openExternal(preset.keyUrl!)}
                              className="flex items-center gap-1 text-[12px] text-[var(--accent-text)] hover:text-[var(--accent-text-hover)] cursor-pointer"
                            >
                              Get key <ExternalLink size={11} />
                            </button>
                          )}
                        </div>
                        <input
                          type="password"
                          value={apiKey}
                          onChange={(e) => setApiKey(e.target.value)}
                          placeholder={
                            editingId
                              ? "••••••••••••"
                              : effectiveKeyOptional
                                ? "Leave empty if not required"
                                : "sk-..."
                          }
                          className="w-full h-9 px-3 rounded-lg bg-[var(--bg-canvas)] text-[13px] text-[var(--fg-primary)] placeholder-[var(--fg-faint)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                        />
                      </div>

                      {preset.needsUrl || showAdvanced ? (
                        <div>
                          <label className="block text-[12px] text-[var(--fg-secondary)] mb-1.5">
                            Server URL
                          </label>
                          <input
                            type="text"
                            value={customUrl}
                            onChange={(e) => setCustomUrl(e.target.value)}
                            placeholder={preset.defaultUrl}
                            className="w-full h-9 px-3 rounded-lg bg-[var(--bg-canvas)] text-[13px] text-[var(--fg-primary)] placeholder-[var(--fg-faint)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                          />
                        </div>
                      ) : (
                        <button
                          type="button"
                          onClick={() => setShowAdvanced(true)}
                          className="flex items-center gap-1 text-[12px] text-[var(--fg-muted)] hover:text-[var(--fg-secondary)] cursor-pointer"
                        >
                          <ChevronDown size={13} /> Advanced
                        </button>
                      )}

                      {connectError && (
                        <p className="text-[12.5px] text-[var(--danger)]">{connectError}</p>
                      )}

                      <div className="flex justify-end pt-1">
                        <button
                          type="submit"
                          disabled={connecting}
                          className="h-9 px-4 rounded-lg bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] text-[13px] font-medium hover:bg-[var(--bg-primary-hover)] disabled:opacity-60 flex items-center gap-2 cursor-pointer"
                        >
                          {connecting && <Loader2 size={14} className="animate-spin" />}
                          {connecting
                            ? "Testing connection…"
                            : editingId
                              ? "Save & verify"
                              : "Connect & load models"}
                        </button>
                      </div>
                    </form>
                  )}

                  {/* Inline model discovery error with manual Retry */}
                  {activeProviderId &&
                    modelErrorByProvider[activeProviderId] &&
                    activeModels.length === 0 &&
                    !formOpen && (
                      <div className="flex items-center justify-between gap-3 px-3.5 py-2.5 rounded-lg bg-[var(--danger-soft)] text-[12.5px] text-[var(--danger)]">
                        <span className="truncate">{modelErrorByProvider[activeProviderId]}</span>
                        <button
                          type="button"
                          onClick={() => void fetchModelsFor(activeProviderId, true)}
                          className="h-7 px-2.5 rounded-md bg-[var(--bg-active)] text-[var(--fg-primary)] hover:bg-[var(--bg-active)] shrink-0 cursor-pointer"
                        >
                          Retry
                        </button>
                      </div>
                    )}

                  {/* Searchable live model picker */}
                  {activeProviderId && activeModels.length > 0 && (
                    <div className="space-y-2.5">
                      <div className="flex items-center justify-between">
                        <h3 className="text-[12.5px] font-medium text-[var(--fg-secondary)]">
                          Choose a default model
                        </h3>
                        <span className="text-[11.5px] text-[var(--fg-muted)] tabular-nums">
                          {matchingModels.length > 60
                            ? `Showing 60 of ${matchingModels.length} — filter to narrow`
                            : `${matchingModels.length} available`}
                        </span>
                      </div>
                      <div className="relative">
                        <Search
                          size={14}
                          className="absolute left-3 top-1/2 -translate-y-1/2 text-[var(--fg-muted)]"
                        />
                        <input
                          type="text"
                          value={modelSearch}
                          onChange={(e) => setModelSearch(e.target.value)}
                          placeholder="Filter models…"
                          className="w-full h-9 pl-9 pr-8 rounded-lg bg-[var(--bg-surface)] text-[13px] text-[var(--fg-primary)] placeholder-[var(--fg-faint)] ring-1 ring-[var(--border-subtle)] focus:outline-none focus:ring-[var(--accent)]"
                        />
                        {modelSearch && (
                          <button
                            type="button"
                            aria-label="Clear model filter"
                            onClick={() => setModelSearch("")}
                            className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                          >
                            <X size={13} />
                          </button>
                        )}
                      </div>
                      <div className="max-h-[240px] overflow-y-auto rounded-xl bg-[var(--bg-surface)] ring-1 ring-[var(--border-subtle)] divide-y divide-[var(--border-subtle)]">
                        {visibleModels.map((m) => {
                          const isActive =
                            data.default_provider === activeProviderId &&
                            data.default_model === m.id;
                          return (
                            <button
                              key={m.id}
                              onClick={() =>
                                void handleActivateCloudProvider(activeProviderId, m.id)
                              }
                              className={`w-full px-3.5 py-2.5 flex items-center justify-between gap-3 text-left transition-colors cursor-pointer ${
                                isActive
                                  ? "bg-[var(--accent)]/12 text-[var(--fg-primary)]"
                                  : "hover:bg-[var(--bg-subtle)] text-[var(--fg-body)]"
                              }`}
                            >
                              <div className="min-w-0">
                                <div className="text-[13px] font-medium truncate">
                                  {m.name || m.id}
                                </div>
                                {m.name && m.name !== m.id && (
                                  <div className="text-[11px] text-[var(--fg-muted)] truncate">
                                    {m.id}
                                  </div>
                                )}
                              </div>
                              {isActive && (
                                <Check size={14} className="text-[var(--accent-text)] shrink-0" />
                              )}
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  )}
                </div>
              )}

              {/* Privacy / memory toggle */}
              <div className="mt-10 pt-6 border-t border-[var(--border-subtle)] flex items-center justify-between gap-6">
                <div>
                  <div className="text-[13.5px] font-medium text-[var(--fg-primary)]">
                    Remember conversation
                  </div>
                  <div className="text-[12.5px] text-[var(--fg-muted)] mt-0.5">
                    Save chat history to reopen later. Follow-up questions in the open chat always keep context.
                  </div>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-label="Remember conversation"
                  aria-checked={rememberChat}
                  onClick={() => void handleToggleRemember(!rememberChat)}
                  className={`relative w-9 h-5 rounded-full transition-colors shrink-0 cursor-pointer ${
                    rememberChat ? "bg-[var(--accent)]" : "bg-[var(--bg-active)]"
                  }`}
                >
                  <span
                    className={`absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform ${
                      rememberChat ? "translate-x-4" : "translate-x-0"
                    }`}
                  />
                </button>
              </div>

              {/* Optional Embeddings (Semantic Hybrid Search) */}
              {data.providers.length > 0 && (
                <div className="mt-8 pt-6 border-t border-[var(--border-subtle)] space-y-3">
                  <div>
                    <div className="text-[13.5px] font-medium text-[var(--fg-primary)]">
                      Semantic search (Embeddings, optional)
                    </div>
                    <div className="text-[12.5px] text-[var(--fg-muted)] mt-0.5">
                      Pair FTS5 keyword search with an OpenAI-compatible embedding model for hybrid ranking.
                    </div>
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    <select
                      aria-label="Embedding provider"
                      value={embedProviderId}
                      onChange={(e) => setEmbedProviderId(e.target.value)}
                      className="h-9 px-3 rounded-lg bg-[var(--bg-input)] text-[12.5px] text-[var(--fg-primary)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)] cursor-pointer"
                    >
                      <option value="">Off (FTS5 only)</option>
                      {data.providers.map((p) => (
                        <option key={p.id} value={p.id}>
                          {p.name}
                        </option>
                      ))}
                    </select>
                    {embedProviderId && (
                      <input
                        type="text"
                        value={embedModel}
                        onChange={(e) => setEmbedModel(e.target.value)}
                        placeholder="e.g. text-embedding-3-small"
                        className="flex-1 min-w-[200px] h-9 px-3 rounded-lg bg-[var(--bg-input)] text-[12.5px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                      />
                    )}
                    <button
                      type="button"
                      disabled={savingEmbed}
                      onClick={() => void handleSaveEmbedding()}
                      className="h-9 px-3.5 rounded-lg bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] text-[12.5px] font-medium hover:bg-[var(--bg-primary-hover)] disabled:opacity-50 cursor-pointer"
                    >
                      {savingEmbed ? "Saving…" : "Save"}
                    </button>
                    {data.embedding_provider && data.embedding_model && (
                      <button
                        type="button"
                        disabled={indexingEmbed}
                        onClick={() => void handleIndexEmbeddings()}
                        className="h-9 px-3.5 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12.5px] text-[var(--fg-primary)] flex items-center gap-1.5 disabled:opacity-50 cursor-pointer"
                      >
                        {indexingEmbed && <Loader2 size={12} className="animate-spin" />}
                        Index project
                      </button>
                    )}
                  </div>
                </div>
              )}
            </>
          )}

          {section === "appearance" && (
            <>
              <header className="mb-7">
                <h1 className="text-[21px] font-semibold tracking-[-0.02em] text-[var(--fg-primary)]">
                  Appearance
                </h1>
                <p className="mt-1 text-[13px] text-[var(--fg-secondary)]">
                  Choose a theme for yt-brain.
                </p>
              </header>
              <div className="grid grid-cols-3 gap-2.5">
                {(
                  [
                    { id: "light", label: "Light", icon: <Sun size={16} /> },
                    { id: "dark", label: "Dark", icon: <Moon size={16} /> },
                    { id: "system", label: "System", icon: <Monitor size={16} /> },
                  ] as { id: ThemePref; label: string; icon: React.ReactNode }[]
                ).map((opt) => {
                  const selected = themePref === opt.id;
                  return (
                    <button
                      key={opt.id}
                      type="button"
                      onClick={() => onThemeChange(opt.id)}
                      className={`p-4 rounded-xl flex flex-col items-center gap-2 transition-colors cursor-pointer ${
                        selected
                          ? "bg-[var(--bg-card-selected)] ring-1 ring-[var(--accent-ring)] text-[var(--fg-primary)]"
                          : "bg-[var(--bg-surface)] hover:bg-[var(--bg-surface-hover)] ring-1 ring-[var(--border-subtle)] text-[var(--fg-secondary)]"
                      }`}
                    >
                      {opt.icon}
                      <span className="text-[13px] font-medium">{opt.label}</span>
                    </button>
                  );
                })}
              </div>
            </>
          )}

          {section === "storage" && (
            <>
              <header className="mb-7">
                <h1 className="text-[21px] font-semibold tracking-[-0.02em] text-[var(--fg-primary)]">
                  Storage
                </h1>
                <p className="mt-1 text-[13px] text-[var(--fg-secondary)]">
                  Everything stays privately on your computer. No account required.
                </p>
              </header>
              <div className="divide-y divide-[var(--border-subtle)] border-y border-[var(--border-subtle)] text-[13.5px]">
                <div className="py-3.5 flex items-center justify-between">
                  <span className="text-[var(--fg-secondary)]">Collections</span>
                  <span className="text-[var(--fg-primary)] tabular-nums">{data.projects.length}</span>
                </div>
                <div className="py-3.5 flex items-center justify-between">
                  <span className="text-[var(--fg-secondary)]">Videos in current collection</span>
                  <span className="text-[var(--fg-primary)] tabular-nums">{data.videos.length}</span>
                </div>
                <div className="py-3.5 space-y-2">
                  <div className="text-[var(--fg-secondary)]">Library folder</div>
                  <div className="text-[12.5px] text-[var(--fg-muted)] select-text break-all">
                    {data.data_dir}
                  </div>
                  <div className="flex items-center gap-2 pt-1">
                    <button
                      onClick={() => void handleOpenDataDir()}
                      className="h-8 px-3 rounded-lg bg-[var(--bg-active)] hover:bg-[var(--bg-active)] text-[12.5px] text-[var(--fg-primary)] flex items-center gap-1.5 cursor-pointer"
                    >
                      <FolderOpen size={13} /> Open folder
                    </button>
                    <button
                      onClick={() => void handleCopyPath()}
                      className="h-8 px-3 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12.5px] text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] flex items-center gap-1.5 cursor-pointer"
                    >
                      <Copy size={13} /> Copy path
                    </button>
                    <button
                      disabled={backingUp}
                      onClick={() => void handleBackupDatabase()}
                      className="h-8 px-3 rounded-lg bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] hover:bg-[var(--bg-primary-hover)] text-[12.5px] font-medium flex items-center gap-1.5 disabled:opacity-50 cursor-pointer"
                    >
                      {backingUp && <Loader2 size={12} className="animate-spin" />}
                      {backingUp ? "Exporting…" : "Export backup (.db)"}
                    </button>
                  </div>
                </div>
                <div className="py-3.5 space-y-2">
                  <div className="text-[var(--fg-secondary)]">Restore from backup (.db)</div>
                  <div className="flex items-center gap-2">
                    <input
                      type="text"
                      value={restorePath}
                      onChange={(e) => setRestorePath(e.target.value)}
                      placeholder="/path/to/yt-brain-backup.db"
                      className="flex-1 h-8 px-2.5 rounded-lg bg-[var(--bg-input)] text-[12px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                    />
                    <button
                      disabled={restoring || !restorePath.trim()}
                      onClick={() => void handleRestoreDatabase()}
                      className="h-8 px-3 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12.5px] text-[var(--fg-primary)] ring-1 ring-[var(--border-default)] disabled:opacity-50 cursor-pointer"
                    >
                      {restoring ? "Restoring…" : "Restore"}
                    </button>
                  </div>
                </div>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
