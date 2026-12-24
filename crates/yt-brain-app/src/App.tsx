import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  ArrowRight,
  ArrowUp,
  Check,
  ChevronDown,
  Copy,
  ExternalLink,
  FileCode2,
  FolderOpen,
  FolderPlus,
  Globe,
  LayoutGrid,
  Library,
  List,
  Loader2,
  MessageSquare,
  Moon,
  PanelRight,
  Pencil,
  Play,
  Search,
  Settings,
  Sun,
  Trash2,
  X,
} from "lucide-react";
import { MarkdownAnswer } from "./components/MarkdownAnswer";
import { SettingsView } from "./components/SettingsView";
import { ThemePref, applyTheme, loadThemePref, resolveTheme } from "./theme";
import {
  AGENT_EFFORT_LEVELS,
  AgentModelEntry,
  AnswerPayload,
  BootstrapPayload,
  ChatSession,
  ChatTurn,
  ModelEntry,
  TranscriptSearchHit,
  VideoMeta,
  LANGUAGES,
  SearchResult,
  TranscriptLine,
  Video,
  formatDuration,
  humanizeError,
} from "./types";

type Tab = "discover" | "library" | "ask" | "skill" | "settings";
type DurationFilter = "all" | "short" | "medium" | "long";
type DiscoverStatusFilter = "all" | "new" | "added";
type LibrarySort = "recent" | "title" | "shortest" | "longest";
type ViewMode = "grid" | "list";

function matchesDuration(secs: number | null | undefined, filter: DurationFilter): boolean {
  if (filter === "all") return true;
  if (secs == null) return false;
  if (filter === "short") return secs < 600;
  if (filter === "medium") return secs >= 600 && secs <= 1800;
  return secs > 1800;
}

const STARTER_PROMPTS = [
  "Summarize the main takeaways",
  "List practical action items",
  "Compare the key arguments",
];

const IS_MAC =
  typeof navigator !== "undefined" &&
  /Mac|iPhone|iPad/i.test(navigator.platform || navigator.userAgent || "");
const MOD_KEY = IS_MAC ? "⌘" : "Ctrl+";

function slugifyClient(raw: string): string {
  return raw
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

function VideoThumbnail({
  src,
  duration,
  fill = false,
}: {
  src: string;
  duration?: string;
  fill?: boolean;
}) {
  const [broken, setBroken] = useState(false);
  return (
    <div
      className={`relative rounded-lg overflow-hidden bg-[var(--bg-surface-hover)] flex items-center justify-center ${
        fill ? "w-full aspect-video" : "w-[144px] h-[81px] shrink-0"
      }`}
    >
      {broken ? (
        <Play size={18} className="text-[var(--fg-faint)]" />
      ) : (
        <img
          src={src}
          alt=""
          loading="lazy"
          onError={() => setBroken(true)}
          className="w-full h-full object-cover"
        />
      )}
      {duration && (
        <span className="absolute bottom-1 right-1 px-1.5 py-0.5 rounded bg-black/80 text-[10.5px] font-medium text-white tabular-nums">
          {duration}
        </span>
      )}
    </div>
  );
}

export default function App() {
  const [tab, setTab] = useState<Tab>("discover");
  const [themePref, setThemePref] = useState<ThemePref>(() => loadThemePref());
  const effectiveTheme = resolveTheme(themePref);
  const [boot, setBoot] = useState<BootstrapPayload | null>(null);

  const handleThemeChange = useCallback((next: ThemePref) => {
    setThemePref(next);
    applyTheme(next);
  }, []);

  useEffect(() => {
    applyTheme(themePref);
    if (themePref !== "system" || !window.matchMedia) return;
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    const listener = () => applyTheme("system");
    mq.addEventListener("change", listener);
    return () => mq.removeEventListener("change", listener);
  }, [themePref]);
  const [bootError, setBootError] = useState<string | null>(null);
  const [toast, setToast] = useState<{ msg: string; isError: boolean } | null>(null);
  const toastTimerRef = useRef<number | null>(null);

  // Sidebar collection management
  const [creatingProject, setCreatingProject] = useState(false);
  const [newProjectName, setNewProjectName] = useState("");
  const [renamingProjectId, setRenamingProjectId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [confirmDeleteProjectId, setConfirmDeleteProjectId] = useState<string | null>(null);

  // Discover state
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [searchLimit, setSearchLimit] = useState(18);
  const [lastSearchedQuery, setLastSearchedQuery] = useState("");
  const [hasSearched, setHasSearched] = useState(false);
  const [results, setResults] = useState<SearchResult[]>([]);
  const [langs, setLangs] = useState<string[]>(["en", "pt"]);
  const [langMenuOpen, setLangMenuOpen] = useState(false);
  const [addingIds, setAddingIds] = useState<Set<string>>(new Set());
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [batchAdding, setBatchAdding] = useState(false);
  const [discoverFilter, setDiscoverFilter] = useState<DiscoverStatusFilter>("all");
  const [discoverDuration, setDiscoverDuration] = useState<DurationFilter>("all");
  const [viewMode, setViewMode] = useState<ViewMode>("grid");
  const [justAddedId, setJustAddedId] = useState<string | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);

  // Library state (saved videos inside active project)
  const [libraryQuery, setLibraryQuery] = useState("");
  const [libraryDuration, setLibraryDuration] = useState<DurationFilter>("all");
  const [librarySort, setLibrarySort] = useState<LibrarySort>("recent");
  const [librarySelectedIds, setLibrarySelectedIds] = useState<Set<string>>(new Set());
  const [bulkDeleting, setBulkDeleting] = useState(false);
  const [confirmBulkDelete, setConfirmBulkDelete] = useState(false);
  const [showGlobalSearch, setShowGlobalSearch] = useState(false);
  const [globalQuery, setGlobalQuery] = useState("");
  const [globalHits, setGlobalHits] = useState<TranscriptSearchHit[]>([]);
  const [searchingGlobal, setSearchingGlobal] = useState(false);

  // Ask state
  const [question, setQuestion] = useState("");
  const [asking, setAsking] = useState(false);
  const [thread, setThread] = useState<ChatTurn[]>([]);
  const [askError, setAskError] = useState<string | null>(null);
  const [showSources, setShowSources] = useState(true);
  const [excludedSourceIds, setExcludedSourceIds] = useState<Set<string>>(new Set());
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
  const [moveTargetProjectId, setMoveTargetProjectId] = useState<string>("");
  const [movingBulk, setMovingBulk] = useState(false);
  const [videoNote, setVideoNote] = useState("");
  const [videoTagsInput, setVideoTagsInput] = useState("");
  const [savingMeta, setSavingMeta] = useState(false);
  const [confirmDeleteVideoId, setConfirmDeleteVideoId] = useState<string | null>(null);
  const [aiPopoverOpen, setAiPopoverOpen] = useState(false);
  const [quickAgentModels, setQuickAgentModels] = useState<Record<string, AgentModelEntry[]>>({});
  const [quickProviderModels, setQuickProviderModels] = useState<Record<string, ModelEntry[]>>({});
  const [loadingQuickModels, setLoadingQuickModels] = useState(false);
  const [quickModelDraft, setQuickModelDraft] = useState("");
  const aiPopoverRef = useRef<HTMLDivElement>(null);
  const chatEndRef = useRef<HTMLDivElement>(null);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const activeProjectRef = useRef<string>("");
  const searchReqRef = useRef(0);
  const transcriptReqRef = useRef(0);
  const askReqRef = useRef(0);
  const skillReqRef = useRef(0);
  const sessionSwitchReqRef = useRef(0);

  // Transcript viewer drawer
  const [viewingVideo, setViewingVideo] = useState<Video | null>(null);
  const [transcriptLines, setTranscriptLines] = useState<TranscriptLine[]>([]);
  const [transcriptQuery, setTranscriptQuery] = useState("");
  const [loadingTranscript, setLoadingTranscript] = useState(false);

  // Skill export state (preview first, explicit save afterward)
  const [skillName, setSkillName] = useState("");
  const [skillDesc, setSkillDesc] = useState("");
  const [generatingSkill, setGeneratingSkill] = useState(false);
  const [skillPreview, setSkillPreview] = useState("");
  const [skillViewMode, setSkillViewMode] = useState<"edit" | "preview">("preview");
  const [savingSkill, setSavingSkill] = useState(false);
  const [skillSavedPath, setSkillSavedPath] = useState<string | null>(null);

  const showToast = useCallback((msg: string, isError = false) => {
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
    }
    setToast({ msg, isError });
    toastTimerRef.current = window.setTimeout(() => {
      setToast(null);
      toastTimerRef.current = null;
    }, 3400);
  }, []);

  const refresh = useCallback(
    async (projectId?: string, resetView = false) => {
      try {
        setBootError(null);
        const next = await invoke<BootstrapPayload>("get_bootstrap", {
          projectId: projectId ?? boot?.active_project_id ?? null,
        });
        const prevRemember = boot?.remember_chat;
        activeProjectRef.current = next.active_project_id;
        setBoot(next);
        if (resetView) {
          askReqRef.current += 1;
          skillReqRef.current += 1;
          transcriptReqRef.current += 1;
          setAsking(false);
          setGeneratingSkill(false);
          setLoadingTranscript(false);
          setThread(next.remember_chat ? next.chat_messages : []);
          setActiveSessionId(next.remember_chat ? (next.chat_sessions[0]?.id ?? null) : null);
          setAskError(null);
          setJustAddedId(null);
          setSelectedIds(new Set());
          setLibraryQuery("");
          setLibrarySelectedIds(new Set());
          setExcludedSourceIds(new Set());
          setConfirmBulkDelete(false);
          setShowGlobalSearch(false);
          setGlobalQuery("");
          setGlobalHits([]);
          setSkillPreview("");
          setSkillSavedPath(null);
          setViewingVideo(null);
          setTranscriptQuery("");
          setConfirmDeleteProjectId(null);
          setConfirmDeleteVideoId(null);
          setRenamingProjectId(null);
        } else if (prevRemember === true && !next.remember_chat) {
          setThread([]);
        } else if (next.remember_chat && thread.length === 0 && next.chat_messages.length > 0) {
          setThread(next.chat_messages);
        }
      } catch (err) {
        const msg = humanizeError(String(err));
        if (!boot) {
          setBootError(msg);
        } else {
          showToast(msg, true);
        }
      }
    },
    [boot, thread.length, showToast],
  );

  useEffect(() => {
    void refresh(undefined, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Auto-scroll chat thread on new turn
  useEffect(() => {
    chatEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [thread.length, asking]);

  // Auto-grow Ask composer
  useEffect(() => {
    const el = composerRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 136)}px`;
  }, [question]);

  // Global keyboard shortcuts
  useEffect(() => {
    function onKey(e: KeyboardEvent) {
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setTab("discover");
        window.setTimeout(() => searchInputRef.current?.focus(), 0);
      } else if (mod && e.key === "1") {
        e.preventDefault();
        setTab("discover");
      } else if (mod && e.key === "2") {
        e.preventDefault();
        setTab("library");
      } else if (mod && e.key === "3") {
        e.preventDefault();
        setTab("ask");
      } else if (mod && e.key === "4") {
        e.preventDefault();
        setTab("skill");
      } else if (mod && e.key === ",") {
        e.preventDefault();
        setTab("settings");
      } else if (e.key === "Escape") {
        setLangMenuOpen(false);
        setCreatingProject(false);
        setRenamingProjectId(null);
        setConfirmDeleteProjectId(null);
        setConfirmDeleteVideoId(null);
        setViewingVideo(null);
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const activeCollection = useMemo(
    () => boot?.projects.find((p) => p.id === boot.active_project_id),
    [boot],
  );

  const savedVideoIds = useMemo(
    () => new Set((boot?.videos ?? []).map((v) => v.video_id)),
    [boot?.videos],
  );

  const videoTitles = useMemo(() => {
    const map: Record<string, string> = {};
    for (const v of boot?.videos ?? []) {
      map[v.video_id] = v.title;
    }
    return map;
  }, [boot?.videos]);

  const activeAiLabel = useMemo(() => {
    if (!boot) return "Set up AI";
    if (boot.default_provider) {
      const p = boot.providers.find((x) => x.id === boot.default_provider);
      return boot.default_model
        ? `${p?.name ?? "AI"} · ${boot.default_model.split("/").pop()}`
        : `${p?.name ?? "AI"} · Choose model`;
    }
    if (boot.default_agent) {
      const a = boot.agents.find((x) => x.id === boot.default_agent);
      return a?.name ?? "Local agent";
    }
    if (boot.agents.length > 0) return boot.agents[0].name;
    return "Set up AI";
  }, [boot]);

  const hasAiReady = Boolean(
    boot &&
      ((boot.default_provider && boot.default_model) ||
        (!boot.default_provider &&
          ((boot.default_agent && boot.agents.some((a) => a.id === boot.default_agent)) ||
            (!boot.default_agent && boot.agents.length > 0)))),
  );

  async function openExternal(url: string) {
    try {
      await invoke("open_external_url", { url });
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  function openTimestamp(videoId: string, seconds: number) {
    void openExternal(
      `https://www.youtube.com/watch?v=${videoId}&t=${Math.floor(seconds)}s`,
    );
  }

  async function handleSearch(e?: React.FormEvent) {
    e?.preventDefault();
    const q = query.trim();
    if (!q || searching) return;
    const reqId = ++searchReqRef.current;
    setSearching(true);
    setHasSearched(true);
    setSearchLimit(18);
    setLastSearchedQuery(q);
    try {
      const urlCount = (q.match(/https?:\/\//g) || []).length;
      const items =
        urlCount >= 2
          ? await invoke<SearchResult[]>("lookup_urls_batch", { rawText: q })
          : await invoke<SearchResult[]>("search_youtube", { query: q, limit: 18 });
      if (reqId !== searchReqRef.current) return;
      setResults(items);
      setSelectedIds(new Set());
    } catch (err) {
      if (reqId !== searchReqRef.current) return;
      setResults([]);
      showToast(humanizeError(String(err)), true);
    } finally {
      if (reqId === searchReqRef.current) {
        setSearching(false);
      }
    }
  }

  async function handleLoadMoreResults() {
    if (!lastSearchedQuery || loadingMore || searchLimit >= 50) return;
    const reqId = searchReqRef.current;
    const nextLimit = Math.min(50, searchLimit + 18);
    setLoadingMore(true);
    try {
      const items = await invoke<SearchResult[]>("search_youtube", {
        query: lastSearchedQuery,
        limit: nextLimit,
      });
      if (reqId !== searchReqRef.current) return;
      setResults(items);
      setSearchLimit(nextLimit);
    } catch (err) {
      if (reqId !== searchReqRef.current) return;
      showToast(humanizeError(String(err)), true);
    } finally {
      if (reqId === searchReqRef.current) {
        setLoadingMore(false);
      }
    }
  }

  async function handleAddVideo(v: SearchResult, quiet = false) {
    if (!boot || addingIds.has(v.id)) return false;
    if (savedVideoIds.has(v.id)) {
      if (!quiet) showToast("Already in this project");
      return false;
    }
    setAddingIds((prev) => new Set(prev).add(v.id));
    try {
      await invoke("add_video", {
        projectId: boot.active_project_id,
        video: {
          id: v.id,
          title: v.title,
          channel: v.channel,
          duration_secs: v.duration_secs,
          url: v.url,
        },
        langs,
      });
      setJustAddedId(v.id);
      setSelectedIds((prev) => {
        const next = new Set(prev);
        next.delete(v.id);
        return next;
      });
      await refresh(boot.active_project_id);
      if (!quiet) showToast("Added to project");
      return true;
    } catch (err) {
      if (!quiet) showToast(humanizeError(String(err)), true);
      return false;
    } finally {
      setAddingIds((prev) => {
        const next = new Set(prev);
        next.delete(v.id);
        return next;
      });
    }
  }

  async function handleAddSelected() {
    if (!boot || batchAdding || selectedIds.size === 0) return;
    const targets = results.filter((v) => selectedIds.has(v.id) && !savedVideoIds.has(v.id));
    if (targets.length === 0) {
      setSelectedIds(new Set());
      return;
    }
    setBatchAdding(true);
    let added = 0;
    let failed = 0;
    for (const v of targets) {
      const ok = await handleAddVideo(v, true);
      if (ok) added += 1;
      else failed += 1;
    }
    setBatchAdding(false);
    setSelectedIds(new Set());
    if (added > 0 && failed === 0) {
      showToast(`Added ${added} ${added === 1 ? "video" : "videos"} to project`);
    } else if (added > 0) {
      showToast(`Added ${added}, ${failed} unavailable`, true);
    } else {
      showToast("Could not add selected videos", true);
    }
  }

  function toggleSelectResult(id: string) {
    if (savedVideoIds.has(id)) return;
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  async function handleDeleteVideo(videoId: string) {
    if (!boot) return;
    try {
      await invoke("delete_video", { projectId: boot.active_project_id, videoId });
      setConfirmDeleteVideoId(null);
      setLibrarySelectedIds((prev) => {
        if (!prev.has(videoId)) return prev;
        const next = new Set(prev);
        next.delete(videoId);
        return next;
      });
      if (viewingVideo?.video_id === videoId) setViewingVideo(null);
      await refresh(boot.active_project_id);
      showToast("Video removed");
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  function toggleSelectLibrary(videoId: string) {
    setConfirmBulkDelete(false);
    setLibrarySelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(videoId)) next.delete(videoId);
      else next.add(videoId);
      return next;
    });
  }

  function toggleSelectAllLibrary() {
    setConfirmBulkDelete(false);
    const visibleIds = filteredLibrary.map((v) => v.video_id);
    const allSelected = visibleIds.length > 0 && visibleIds.every((id) => librarySelectedIds.has(id));
    setLibrarySelectedIds((prev) => {
      const next = new Set(prev);
      if (allSelected) {
        visibleIds.forEach((id) => next.delete(id));
      } else {
        visibleIds.forEach((id) => next.add(id));
      }
      return next;
    });
  }

  async function handleBulkDeleteLibrary() {
    if (!boot || librarySelectedIds.size === 0 || bulkDeleting) return;
    const targets = Array.from(librarySelectedIds);
    setBulkDeleting(true);
    let removed = 0;
    let failed = 0;
    for (const videoId of targets) {
      try {
        await invoke("delete_video", { projectId: boot.active_project_id, videoId });
        removed += 1;
        if (viewingVideo?.video_id === videoId) setViewingVideo(null);
      } catch {
        failed += 1;
      }
    }
    setBulkDeleting(false);
    setConfirmBulkDelete(false);
    setLibrarySelectedIds(new Set());
    await refresh(boot.active_project_id);
    if (failed === 0) {
      showToast(`Removed ${removed} ${removed === 1 ? "video" : "videos"}`);
    } else {
      showToast(`Removed ${removed}, failed ${failed}`, true);
    }
  }

  async function handleBulkMoveOrCopy(move: boolean) {
    if (!boot || librarySelectedIds.size === 0 || !moveTargetProjectId || movingBulk) return;
    if (moveTargetProjectId === boot.active_project_id) return;
    const targets = Array.from(librarySelectedIds);
    setMovingBulk(true);
    let ok = 0;
    let skipped = 0;
    for (const videoId of targets) {
      try {
        const done = await invoke<boolean>(
          move ? "move_video_to_project" : "copy_video_to_project",
          {
            sourceProjectId: boot.active_project_id,
            videoId,
            targetProjectId: moveTargetProjectId,
          },
        );
        if (done) ok += 1;
        else skipped += 1;
      } catch {
        skipped += 1;
      }
    }
    setMovingBulk(false);
    setLibrarySelectedIds(new Set());
    await refresh(boot.active_project_id);
    const destName = boot.projects.find((p) => p.id === moveTargetProjectId)?.name ?? "project";
    showToast(
      `${move ? "Moved" : "Copied"} ${ok} ${ok === 1 ? "video" : "videos"} to ${destName}${
        skipped > 0 ? ` (${skipped} skipped)` : ""
      }`,
    );
  }

  async function handleSwitchSession(sessionId: string) {
    if (!boot) return;
    askReqRef.current += 1;
    const reqId = ++sessionSwitchReqRef.current;
    setAsking(false);
    setAskError(null);
    setActiveSessionId(sessionId);
    try {
      const msgs = await invoke<ChatTurn[]>("get_chat_session_messages", { sessionId });
      if (reqId !== sessionSwitchReqRef.current) return;
      setThread(msgs);
    } catch (err) {
      if (reqId !== sessionSwitchReqRef.current) return;
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleNewChatSession() {
    if (!boot) return;
    askReqRef.current += 1;
    setAsking(false);
    setAskError(null);
    setThread([]);
    if (!boot.remember_chat) {
      setActiveSessionId(null);
      return;
    }
    try {
      const created = await invoke<ChatSession>("create_chat_session", {
        projectId: boot.active_project_id,
        title: "New chat",
      });
      setActiveSessionId(created.id);
      await refresh(boot.active_project_id);
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleDeleteChatSession(sessionId: string) {
    if (!boot) return;
    try {
      await invoke("delete_chat_session", { sessionId });
      const remaining = boot.chat_sessions.filter((s) => s.id !== sessionId);
      const nextSession = remaining[0] ?? null;
      setActiveSessionId(nextSession?.id ?? null);
      if (nextSession) {
        const msgs = await invoke<ChatTurn[]>("get_chat_session_messages", {
          sessionId: nextSession.id,
        });
        setThread(msgs);
      } else {
        setThread([]);
      }
      await refresh(boot.active_project_id);
      showToast("Chat deleted");
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleGlobalTranscriptSearch(e?: React.FormEvent) {
    e?.preventDefault();
    if (!boot || !globalQuery.trim()) {
      setGlobalHits([]);
      return;
    }
    setSearchingGlobal(true);
    try {
      const hits = await invoke<TranscriptSearchHit[]>("search_project_transcripts", {
        projectId: boot.active_project_id,
        query: globalQuery.trim(),
        limit: 40,
      });
      setGlobalHits(hits);
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    } finally {
      setSearchingGlobal(false);
    }
  }

  async function handleSaveVideoMeta() {
    if (!boot || !viewingVideo || savingMeta) return;
    setSavingMeta(true);
    try {
      const tags = videoTagsInput
        .split(",")
        .map((t) => t.trim())
        .filter(Boolean);
      await invoke("save_video_note", {
        projectId: boot.active_project_id,
        videoId: viewingVideo.video_id,
        content: videoNote,
      });
      await invoke("save_video_tags", {
        projectId: boot.active_project_id,
        videoId: viewingVideo.video_id,
        tags,
      });
      showToast("Note & tags saved");
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    } finally {
      setSavingMeta(false);
    }
  }

  async function handleViewTranscript(v: Video) {
    if (!boot) return;
    const reqId = ++transcriptReqRef.current;
    setViewingVideo(v);
    setTranscriptQuery("");
    setVideoNote("");
    setVideoTagsInput("");
    setLoadingTranscript(true);
    setTranscriptLines([]);
    try {
      const [lines, meta] = await Promise.all([
        invoke<TranscriptLine[]>("get_video_transcript", {
          projectId: boot.active_project_id,
          videoId: v.video_id,
        }),
        invoke<VideoMeta>("get_video_meta", {
          projectId: boot.active_project_id,
          videoId: v.video_id,
        }).catch(() => ({ note: "", tags: [] })),
      ]);
      if (reqId !== transcriptReqRef.current) return;
      setTranscriptLines(lines);
      setVideoNote(meta.note);
      setVideoTagsInput(meta.tags.join(", "));
    } catch (err) {
      if (reqId !== transcriptReqRef.current) return;
      showToast(humanizeError(String(err)), true);
    } finally {
      if (reqId === transcriptReqRef.current) {
        setLoadingTranscript(false);
      }
    }
  }

  async function handleCreateProject(e: React.FormEvent) {
    e.preventDefault();
    const name = newProjectName.trim();
    if (!name) return;
    try {
      const created = await invoke<{ id: string }>("create_project", { name });
      setNewProjectName("");
      setCreatingProject(false);
      await refresh(created.id, true);
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleRenameProject(e: React.FormEvent, projectId: string) {
    e.preventDefault();
    const name = renameDraft.trim();
    if (!name) {
      setRenamingProjectId(null);
      return;
    }
    try {
      await invoke("rename_project", { id: projectId, name });
      setRenamingProjectId(null);
      await refresh(boot?.active_project_id);
      showToast("Project renamed");
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleDeleteProject(projectId: string) {
    try {
      await invoke("delete_project", { id: projectId });
      setConfirmDeleteProjectId(null);
      await refresh(undefined, true);
      showToast("Project deleted");
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleAsk(promptOverride?: string) {
    const q = (promptOverride ?? question).trim();
    if (!boot || !q || asking) return;
    const includedVideoIds = boot.videos
      .filter((v) => !excludedSourceIds.has(v.video_id))
      .map((v) => v.video_id);
    if (includedVideoIds.length === 0) {
      setAskError("Select at least one video in the Sources panel.");
      return;
    }
    const targetProjectId = boot.active_project_id;
    const reqId = ++askReqRef.current;
    const priorHistory = thread.slice(-12).map((m) => ({
      role: m.role,
      content: m.content,
    }));
    setAsking(true);
    setAskError(null);
    setQuestion("");
    setThread((prev) => [...prev, { role: "user", content: q }]);
    try {
      const res = await invoke<AnswerPayload>("ask_question", {
        projectId: targetProjectId,
        question: q,
        videoIds: includedVideoIds.length === boot.videos.length ? null : includedVideoIds,
        history: priorHistory,
        sessionId: activeSessionId,
      });
      if (reqId !== askReqRef.current || activeProjectRef.current !== targetProjectId) return;
      if (res.session_id) {
        setActiveSessionId(res.session_id);
      }
      setThread((prev) => [
        ...prev,
        {
          role: "assistant",
          content: res.answer,
          citations: res.citations,
          reusedSession: Boolean(res.reused_session),
        },
      ]);
      if (res.session_id && res.session_id !== activeSessionId) {
        void refresh(targetProjectId, false);
      }
    } catch (err) {
      if (reqId !== askReqRef.current || activeProjectRef.current !== targetProjectId) return;
      const msg = humanizeError(String(err));
      setAskError(msg);
      setThread((prev) => prev.slice(0, -1));
      setQuestion((cur) => (cur.trim().length > 0 ? cur : q));
    } finally {
      if (reqId === askReqRef.current) {
        setAsking(false);
      }
    }
  }

  async function loadQuickModelsForActive(nextAgentId?: string, nextProviderId?: string) {
    setLoadingQuickModels(true);
    try {
      if (nextProviderId) {
        const list = await invoke<ModelEntry[]>("load_provider_models", {
          providerId: nextProviderId,
        });
        setQuickProviderModels((prev) => ({ ...prev, [nextProviderId]: list }));
      } else if (nextAgentId) {
        const list = await invoke<AgentModelEntry[]>("list_agent_models", {
          agentId: nextAgentId,
        });
        setQuickAgentModels((prev) => ({ ...prev, [nextAgentId]: list }));
      }
    } catch {
      /* ignore; manual input fallback still works */
    } finally {
      setLoadingQuickModels(false);
    }
  }

  useEffect(() => {
    if (!aiPopoverOpen) return;
    const onDocClick = (e: MouseEvent) => {
      if (aiPopoverRef.current && !aiPopoverRef.current.contains(e.target as Node)) {
        setAiPopoverOpen(false);
      }
    };
    window.addEventListener("mousedown", onDocClick);
    return () => window.removeEventListener("mousedown", onDocClick);
  }, [aiPopoverOpen]);

  async function handleQuickSwitchAgent(agentId: string) {
    if (!boot) return;
    try {
      await invoke("save_preferences", {
        mode: "agent",
        agentId,
        providerId: null,
        model: null,
        rememberChat: boot.remember_chat,
      });
      await refresh(boot.active_project_id, false);
      setQuickModelDraft(boot.agent_models[agentId] ?? "");
      if (!quickAgentModels[agentId]) {
        void loadQuickModelsForActive(agentId, undefined);
      }
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleQuickSwitchProvider(providerId: string) {
    if (!boot) return;
    try {
      let modelList = quickProviderModels[providerId];
      if (!modelList) {
        setLoadingQuickModels(true);
        try {
          modelList = await invoke<ModelEntry[]>("load_provider_models", { providerId });
          setQuickProviderModels((prev) => ({ ...prev, [providerId]: modelList! }));
        } finally {
          setLoadingQuickModels(false);
        }
      }
      const model =
        boot.default_provider === providerId && boot.default_model
          ? boot.default_model
          : modelList?.[0]?.id ?? null;
      if (!model) {
        showToast("Could not load any models for this service.", true);
        return;
      }
      await invoke("save_preferences", {
        mode: "cloud",
        agentId: null,
        providerId,
        model,
        rememberChat: boot.remember_chat,
      });
      await refresh(boot.active_project_id, false);
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleQuickAgentModel(agentId: string, model: string) {
    try {
      await invoke("save_agent_model", { agentId, model: model.trim() || null });
      await refresh(boot?.active_project_id, false);
      showToast(model.trim() ? `Model: ${model}` : "Using default model");
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleQuickAgentEffort(agentId: string, effort: string) {
    try {
      await invoke("save_agent_effort", { agentId, effort: effort.trim() || null });
      await refresh(boot?.active_project_id, false);
      showToast(effort ? `Effort: ${effort}` : "Using default effort");
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleQuickProviderModel(providerId: string, model: string) {
    if (!boot) return;
    try {
      await invoke("save_preferences", {
        mode: "cloud",
        agentId: null,
        providerId,
        model,
        rememberChat: boot.remember_chat,
      });
      await refresh(boot.active_project_id, false);
      showToast(`Model: ${model}`);
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleClearChat() {
    if (!boot) return;
    askReqRef.current += 1;
    setAsking(false);
    try {
      await invoke("clear_chat_history", {
        projectId: boot.active_project_id,
        sessionId: boot.remember_chat ? activeSessionId : null,
      });
      setThread([]);
      setAskError(null);
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  async function handleCopyText(text: string, label = "Copied") {
    try {
      await navigator.clipboard.writeText(text);
      showToast(label);
    } catch {
      showToast("Could not copy", true);
    }
  }

  async function handleGenerateSkill(e: React.FormEvent) {
    e.preventDefault();
    if (!boot || !skillName.trim() || generatingSkill) return;
    const includedVideoIds = boot.videos
      .filter((v) => !excludedSourceIds.has(v.video_id))
      .map((v) => v.video_id);
    if (includedVideoIds.length === 0) {
      showToast("Select at least one video for the skill.", true);
      return;
    }
    const targetProjectId = boot.active_project_id;
    const reqId = ++skillReqRef.current;
    setGeneratingSkill(true);
    setSkillSavedPath(null);
    try {
      const md = await invoke<string>("generate_skill_preview", {
        projectId: targetProjectId,
        name: skillName.trim(),
        description: skillDesc.trim() || null,
        videoIds: includedVideoIds.length === boot.videos.length ? null : includedVideoIds,
      });
      if (reqId !== skillReqRef.current || activeProjectRef.current !== targetProjectId) return;
      setSkillPreview(md);
      setSkillViewMode("preview");
    } catch (err) {
      if (reqId !== skillReqRef.current || activeProjectRef.current !== targetProjectId) return;
      showToast(humanizeError(String(err)), true);
    } finally {
      if (reqId === skillReqRef.current) {
        setGeneratingSkill(false);
      }
    }
  }

  async function handleSaveSkill(overwrite = false) {
    if (!skillName.trim() || !skillPreview.trim() || savingSkill) return;
    setSavingSkill(true);
    try {
      const path = await invoke<string>("save_skill_file", {
        name: skillName.trim(),
        content: skillPreview,
        overwrite,
      });
      setSkillSavedPath(path);
      showToast("Skill saved");
    } catch (err) {
      const raw = String(err);
      if (raw.startsWith("EXISTS:")) {
        const msg = raw.slice("EXISTS:".length);
        if (window.confirm(`${msg}\n\nOverwrite the existing SKILL.md?`)) {
          setSavingSkill(false);
          await handleSaveSkill(true);
          return;
        }
        return;
      }
      showToast(humanizeError(raw), true);
    } finally {
      setSavingSkill(false);
    }
  }

  async function handleRevealSkillDir() {
    try {
      await invoke("reveal_skill_dir", { name: skillName.trim() });
    } catch (err) {
      showToast(humanizeError(String(err)), true);
    }
  }

  const langLabel = useMemo(() => {
    const picked = LANGUAGES.filter((l) => langs.includes(l.code)).map((l) => l.label);
    if (picked.length === 0) return "Any";
    if (picked.length === 1) return picked[0];
    if (picked.length === 2) return `${picked[0]}, ${picked[1]}`;
    return `${picked.length} languages`;
  }, [langs]);

  const skillSlug = slugifyClient(skillName);

  // Startup loading / error recovery
  if (!boot) {
    return (
      <div className="h-full flex flex-col items-center justify-center bg-[var(--bg-canvas)] text-[var(--fg-secondary)] gap-3">
        {bootError ? (
          <>
            <p className="text-[14px] text-[var(--danger)]">{bootError}</p>
            <button
              onClick={() => void refresh(undefined, true)}
              className="h-9 px-4 rounded-lg bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] text-[13px] font-medium hover:bg-[var(--bg-primary-hover)] cursor-pointer"
            >
              Retry
            </button>
          </>
        ) : (
          <Loader2 size={18} className="animate-spin text-[var(--fg-muted)]" />
        )}
      </div>
    );
  }

  const primaryNav: { id: Tab; label: string; icon: React.ReactNode; count?: number; shortcut: string }[] = [
    { id: "discover", label: "Discover", icon: <Search size={15} />, shortcut: `${MOD_KEY}1` },
    {
      id: "library",
      label: "Library",
      icon: <Library size={15} />,
      count: boot.videos.length || undefined,
      shortcut: `${MOD_KEY}2`,
    },
    {
      id: "ask",
      label: "Ask",
      icon: <MessageSquare size={15} />,
      shortcut: `${MOD_KEY}3`,
    },
    { id: "skill", label: "Export Skill", icon: <FileCode2 size={15} />, shortcut: `${MOD_KEY}4` },
  ];

  const filteredResults = results.filter((v) => {
    const added = savedVideoIds.has(v.id);
    if (discoverFilter === "new" && added) return false;
    if (discoverFilter === "added" && !added) return false;
    return matchesDuration(v.duration_secs, discoverDuration);
  });

  const selectableVisible = filteredResults.filter((v) => !savedVideoIds.has(v.id));
  const allVisibleSelected =
    selectableVisible.length > 0 && selectableVisible.every((v) => selectedIds.has(v.id));

  const filteredLibrary = (() => {
    const q = libraryQuery.trim().toLowerCase();
    const list = boot.videos.filter((v) => {
      if (!matchesDuration(v.duration_secs, libraryDuration)) return false;
      if (!q) return true;
      return (
        v.title.toLowerCase().includes(q) ||
        (v.channel ?? "").toLowerCase().includes(q)
      );
    });
    if (librarySort === "title") {
      return [...list].sort((a, b) => a.title.localeCompare(b.title));
    }
    if (librarySort === "shortest") {
      return [...list].sort(
        (a, b) => (a.duration_secs ?? Number.MAX_SAFE_INTEGER) - (b.duration_secs ?? Number.MAX_SAFE_INTEGER),
      );
    }
    if (librarySort === "longest") {
      return [...list].sort((a, b) => (b.duration_secs ?? -1) - (a.duration_secs ?? -1));
    }
    return list;
  })();

  return (
    <div className="h-full flex bg-[var(--bg-canvas)] text-[var(--fg-primary)] overflow-hidden">
      {/* Sidebar */}
      <aside className="w-[220px] shrink-0 flex flex-col bg-[var(--bg-sidebar)] border-r border-[var(--border-subtle)] px-3 py-4">
        <div className="flex items-center gap-2.5 px-2 mb-6">
          <img
            src="/app-icon.png"
            alt="yt-brain"
            className="w-7 h-7 rounded-lg shrink-0 object-cover"
          />
          <span className="text-[14.5px] font-semibold tracking-[-0.02em]">
            yt-brain
          </span>
        </div>

        {/* Projects (workspace selector) */}
        <div className="mb-5">
          <div className="flex items-center justify-between px-2.5 mb-1.5">
            <span className="text-[11px] font-medium text-[var(--fg-muted)] tracking-[0.02em]">
              Projects
            </span>
            <button
              aria-label="New project"
              title="New project"
              onClick={() => setCreatingProject((v) => !v)}
              className="text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
            >
              <FolderPlus size={13} />
            </button>
          </div>

          {creatingProject && (
            <form onSubmit={handleCreateProject} className="px-1.5 mb-1.5">
              <input
                autoFocus
                value={newProjectName}
                onChange={(e) => setNewProjectName(e.target.value)}
                onBlur={() => {
                  if (!newProjectName.trim()) setCreatingProject(false);
                }}
                placeholder="Project name"
                className="w-full h-7 px-2.5 rounded-md bg-[var(--bg-canvas)] text-[12.5px] text-[var(--fg-primary)] placeholder-[var(--fg-faint)] ring-1 ring-[var(--border-strong)] focus:outline-none focus:ring-[var(--accent)]"
              />
            </form>
          )}

          <div className="space-y-0.5 max-h-[220px] overflow-y-auto">
            {boot.projects.map((p) => {
              const active = p.id === boot.active_project_id;
              const confirming = confirmDeleteProjectId === p.id;
              const renaming = renamingProjectId === p.id;
              if (renaming) {
                return (
                  <form
                    key={p.id}
                    onSubmit={(e) => void handleRenameProject(e, p.id)}
                    className="px-1"
                  >
                    <input
                      autoFocus
                      value={renameDraft}
                      onChange={(e) => setRenameDraft(e.target.value)}
                      onBlur={() => setRenamingProjectId(null)}
                      className="w-full h-7 px-2 rounded-md bg-[var(--bg-canvas)] text-[12.5px] text-[var(--fg-primary)] ring-1 ring-[var(--accent)] focus:outline-none"
                    />
                  </form>
                );
              }
              return (
                <div
                  key={p.id}
                  className={`group flex items-center justify-between h-7 px-2 rounded-md transition-colors ${
                    active ? "bg-[var(--bg-active)]" : "hover:bg-[var(--bg-subtle)]"
                  }`}
                >
                  <button
                    onClick={() => {
                      void refresh(p.id, true);
                      if (tab === "settings") {
                        setTab(p.video_count > 0 ? "library" : "discover");
                      }
                    }}
                    onDoubleClick={() => {
                      setRenameDraft(p.name);
                      setRenamingProjectId(p.id);
                    }}
                    className={`flex-1 min-w-0 flex items-center justify-between gap-2 text-left text-[12.5px] cursor-pointer ${
                      active ? "text-[var(--fg-primary)] font-medium" : "text-[var(--fg-secondary)] hover:text-[var(--fg-primary)]"
                    }`}
                  >
                    <span className="truncate">{p.name}</span>
                    {!confirming && p.video_count > 0 && (
                      <span
                        className={`text-[11px] text-[var(--fg-faint)] tabular-nums ${
                          active ? "hidden" : "group-hover:hidden"
                        }`}
                      >
                        {p.video_count}
                      </span>
                    )}
                  </button>
                  {confirming ? (
                    <div className="flex items-center gap-1 ml-1 shrink-0">
                      <button
                        onClick={() => void handleDeleteProject(p.id)}
                        className="text-[11px] font-medium text-[var(--danger)] hover:underline cursor-pointer"
                      >
                        Delete
                      </button>
                      <button
                        aria-label="Cancel delete"
                        onClick={() => setConfirmDeleteProjectId(null)}
                        className="text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                      >
                        <X size={11} />
                      </button>
                    </div>
                  ) : (
                    <div
                      className={`${
                        active ? "flex" : "hidden group-hover:flex"
                      } items-center gap-0.5 shrink-0`}
                    >
                      <button
                        aria-label={`Rename ${p.name}`}
                        title="Rename project"
                        onClick={(e) => {
                          e.stopPropagation();
                          setRenameDraft(p.name);
                          setRenamingProjectId(p.id);
                        }}
                        className="flex items-center justify-center w-5 h-5 rounded text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                      >
                        <Pencil size={10} />
                      </button>
                      <button
                        aria-label={`Delete ${p.name}`}
                        title={
                          boot.projects.length > 1
                            ? "Delete project"
                            : "Clear and reset default project"
                        }
                        onClick={(e) => {
                          e.stopPropagation();
                          setConfirmDeleteProjectId(p.id);
                        }}
                        className="flex items-center justify-center w-5 h-5 rounded text-[var(--fg-muted)] hover:text-[var(--danger)] cursor-pointer"
                      >
                        <Trash2 size={11} />
                      </button>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>

        {/* Active project workspace navigation */}
        <div className="flex-1 min-h-0 flex flex-col">
          <div className="px-2.5 mb-1.5 text-[11px] font-medium text-[var(--fg-muted)] truncate">
            {activeCollection ? `In ${activeCollection.name}` : "Workspace"}
          </div>
          <nav className="space-y-0.5">
            {primaryNav.map((item) => {
              const active = tab === item.id;
              return (
                <button
                  key={item.id}
                  title={`${item.label} (${item.shortcut})`}
                  onClick={() => setTab(item.id)}
                  className={`w-full h-8 px-2.5 rounded-md flex items-center justify-between text-[13px] transition-colors cursor-pointer ${
                    active
                      ? "bg-[var(--bg-active)] text-[var(--fg-primary)] font-medium"
                      : "text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)]"
                  }`}
                >
                  <span className="flex items-center gap-2.5">
                    <span className={active ? "text-[var(--fg-primary)]" : "text-[var(--fg-muted)]"}>
                      {item.icon}
                    </span>
                    {item.label}
                  </span>
                  {item.count !== undefined && (
                    <span className="text-[11px] text-[var(--fg-muted)] tabular-nums">
                      {item.count}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Unified Settings + AI status button + quick theme toggle */}
        <div className="pt-3 border-t border-[var(--border-subtle)] flex items-center gap-1">
          <button
            title={`Settings (${MOD_KEY},)`}
            onClick={() => setTab("settings")}
            className={`flex-1 min-w-0 px-2.5 py-2 rounded-lg flex items-center gap-2.5 text-left transition-colors cursor-pointer ${
              tab === "settings"
                ? "bg-[var(--bg-active)] text-[var(--fg-primary)]"
                : "text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)]"
            }`}
          >
            <Settings
              size={15}
              className={tab === "settings" ? "text-[var(--fg-primary)] shrink-0" : "text-[var(--fg-muted)] shrink-0"}
            />
            <div className="min-w-0 flex-1">
              <div className="text-[13px] font-medium leading-tight">Settings</div>
              <div className="flex items-center gap-1.5 mt-0.5">
                <span
                  className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                    hasAiReady ? "bg-[var(--success)]" : "bg-[var(--warning)]"
                  }`}
                />
                <span className="text-[11px] text-[var(--fg-muted)] truncate">
                  {activeAiLabel}
                </span>
              </div>
            </div>
          </button>
          <button
            type="button"
            aria-label={effectiveTheme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
            title={effectiveTheme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
            onClick={() => handleThemeChange(effectiveTheme === "dark" ? "light" : "dark")}
            className="w-8 h-8 rounded-lg flex items-center justify-center text-[var(--fg-muted)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)] shrink-0 transition-colors cursor-pointer"
          >
            {effectiveTheme === "dark" ? <Sun size={15} /> : <Moon size={15} />}
          </button>
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 min-w-0 flex flex-col relative">
        {tab === "discover" && (
          <div className="flex-1 min-h-0 flex flex-col px-8 pt-7">
            <div className="max-w-[1120px] w-full mx-auto flex flex-col min-h-0 flex-1">
              <header className="mb-5 flex items-baseline justify-between gap-4">
                <div>
                  <h1 className="text-[22px] font-semibold tracking-[-0.025em] text-[var(--fg-primary)]">
                    Discover
                  </h1>
                  <p className="mt-1 text-[13px] text-[var(--fg-secondary)]">
                    Search YouTube or paste a video link to add to{" "}
                    <span className="text-[var(--fg-primary)] font-medium">{activeCollection?.name}</span>.
                  </p>
                </div>
                <span className="text-[11.5px] text-[var(--fg-faint)] hidden sm:inline">{MOD_KEY}K</span>
              </header>

              <form onSubmit={handleSearch} className="flex items-center gap-2 mb-4 relative">
                <div className="relative flex-1">
                  <Search
                    size={15}
                    className="absolute left-3.5 top-1/2 -translate-y-1/2 text-[var(--fg-muted)]"
                  />
                  <input
                    ref={searchInputRef}
                    type="text"
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                    placeholder="Search YouTube or paste a video link…"
                    className="w-full h-10 pl-10 pr-8 rounded-xl bg-[var(--bg-input)] text-[13.5px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)] transition-shadow"
                  />
                  {query && (
                    <button
                      type="button"
                      aria-label="Clear search"
                      onClick={() => {
                        setQuery("");
                        searchInputRef.current?.focus();
                      }}
                      className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                    >
                      <X size={14} />
                    </button>
                  )}
                </div>

                {/* Language dropdown */}
                <div className="relative">
                  <button
                    type="button"
                    onClick={() => setLangMenuOpen((v) => !v)}
                    className="h-10 px-3 rounded-xl bg-[var(--bg-input)] ring-1 ring-[var(--border-default)] hover:bg-[var(--bg-surface-hover)] text-[12.5px] text-[var(--fg-body)] flex items-center gap-1.5 whitespace-nowrap cursor-pointer"
                  >
                    <Globe size={14} className="text-[var(--fg-muted)]" />
                    <span>{langLabel}</span>
                    <ChevronDown size={13} className="text-[var(--fg-muted)]" />
                  </button>
                  {langMenuOpen && (
                    <>
                      <div
                        className="fixed inset-0 z-10"
                        onClick={() => setLangMenuOpen(false)}
                      />
                      <div className="absolute right-0 mt-1.5 w-[184px] rounded-xl bg-[var(--bg-popover)] ring-1 ring-[var(--border-strong)] shadow-2xl p-1.5 z-20">
                        <div className="px-2 py-1 text-[11px] font-medium text-[var(--fg-muted)]">
                          Transcript languages
                        </div>
                        {LANGUAGES.map((l) => {
                          const checked = langs.includes(l.code);
                          return (
                            <button
                              type="button"
                              key={l.code}
                              onClick={() =>
                                setLangs((prev) =>
                                  prev.includes(l.code)
                                    ? prev.filter((c) => c !== l.code)
                                    : [...prev, l.code],
                                )
                              }
                              className="w-full h-8 px-2 rounded-lg flex items-center justify-between text-[12.5px] text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)] cursor-pointer"
                            >
                              <span>{l.label}</span>
                              {checked && <Check size={13} className="text-[var(--accent-text)]" />}
                            </button>
                          );
                        })}
                      </div>
                    </>
                  )}
                </div>

                <button
                  type="submit"
                  disabled={searching}
                  className="h-10 px-4 rounded-xl bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] text-[13px] font-medium hover:bg-[var(--bg-primary-hover)] disabled:opacity-60 flex items-center gap-2 shrink-0 cursor-pointer"
                >
                  {searching && <Loader2 size={14} className="animate-spin" />}
                  Search
                </button>
              </form>

              {/* Filter + View + Batch toolbar */}
              {results.length > 0 && !searching && (
                <div className="mb-4 flex flex-wrap items-center justify-between gap-2 pb-3 border-b border-[var(--border-subtle)]">
                  <div className="flex flex-wrap items-center gap-2">
                    <div className="inline-flex rounded-lg bg-[var(--bg-subtle)] p-0.5">
                      {(
                        [
                          { id: "all", label: `All (${results.length})` },
                          { id: "new", label: "Not added" },
                          { id: "added", label: "In project" },
                        ] as { id: DiscoverStatusFilter; label: string }[]
                      ).map((f) => (
                        <button
                          key={f.id}
                          type="button"
                          onClick={() => setDiscoverFilter(f.id)}
                          className={`h-7 px-2.5 rounded-md text-[12px] transition-colors cursor-pointer ${
                            discoverFilter === f.id
                              ? "bg-[var(--bg-canvas)] text-[var(--fg-primary)] font-medium shadow-sm"
                              : "text-[var(--fg-secondary)] hover:text-[var(--fg-primary)]"
                          }`}
                        >
                          {f.label}
                        </button>
                      ))}
                    </div>

                    <select
                      aria-label="Filter by duration"
                      value={discoverDuration}
                      onChange={(e) => setDiscoverDuration(e.target.value as DurationFilter)}
                      className="h-8 px-2.5 rounded-lg bg-[var(--bg-input)] text-[12px] text-[var(--fg-body)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)] cursor-pointer"
                    >
                      <option value="all">Any length</option>
                      <option value="short">&lt; 10 min</option>
                      <option value="medium">10–30 min</option>
                      <option value="long">&gt; 30 min</option>
                    </select>

                    {selectableVisible.length > 0 && (
                      <button
                        type="button"
                        onClick={() => {
                          if (allVisibleSelected) {
                            setSelectedIds((prev) => {
                              const next = new Set(prev);
                              selectableVisible.forEach((v) => next.delete(v.id));
                              return next;
                            });
                          } else {
                            setSelectedIds((prev) => {
                              const next = new Set(prev);
                              selectableVisible.forEach((v) => next.add(v.id));
                              return next;
                            });
                          }
                        }}
                        className="h-8 px-2.5 rounded-lg text-[12px] text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)] cursor-pointer"
                      >
                        {allVisibleSelected ? "Clear selection" : "Select all"}
                      </button>
                    )}
                  </div>

                  <div className="flex items-center gap-2">
                    {selectedIds.size > 0 && (
                      <button
                        type="button"
                        disabled={batchAdding}
                        onClick={() => void handleAddSelected()}
                        className="h-8 px-3 rounded-lg bg-[var(--accent)] text-white text-[12.5px] font-medium hover:opacity-90 disabled:opacity-60 flex items-center gap-1.5 cursor-pointer"
                      >
                        {batchAdding && <Loader2 size={13} className="animate-spin" />}
                        {batchAdding ? "Adding…" : `Add selected (${selectedIds.size})`}
                      </button>
                    )}

                    <div className="inline-flex rounded-lg bg-[var(--bg-subtle)] p-0.5">
                      <button
                        type="button"
                        aria-label="Grid view"
                        title="Grid view"
                        onClick={() => setViewMode("grid")}
                        className={`h-7 w-7 rounded-md flex items-center justify-center cursor-pointer ${
                          viewMode === "grid"
                            ? "bg-[var(--bg-canvas)] text-[var(--fg-primary)] shadow-sm"
                            : "text-[var(--fg-muted)] hover:text-[var(--fg-primary)]"
                        }`}
                      >
                        <LayoutGrid size={14} />
                      </button>
                      <button
                        type="button"
                        aria-label="List view"
                        title="List view"
                        onClick={() => setViewMode("list")}
                        className={`h-7 w-7 rounded-md flex items-center justify-center cursor-pointer ${
                          viewMode === "list"
                            ? "bg-[var(--bg-canvas)] text-[var(--fg-primary)] shadow-sm"
                            : "text-[var(--fg-muted)] hover:text-[var(--fg-primary)]"
                        }`}
                      >
                        <List size={14} />
                      </button>
                    </div>
                  </div>
                </div>
              )}

              <div className="flex-1 overflow-y-auto -mx-2 pl-2 pr-3 pb-8">
                {searching ? (
                  <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
                    {[0, 1, 2, 3, 4, 5].map((i) => (
                      <div key={i} className="space-y-2.5 animate-pulse">
                        <div className="w-full aspect-video rounded-lg bg-[var(--bg-subtle)]" />
                        <div className="h-4 w-5/6 rounded bg-[var(--bg-subtle)]" />
                        <div className="h-3 w-1/2 rounded bg-[var(--bg-subtle)]" />
                      </div>
                    ))}
                  </div>
                ) : results.length === 0 ? (
                  <div className="min-h-full flex flex-col items-center justify-center pb-20 text-center">
                    <p className="text-[14px] text-[var(--fg-secondary)]">
                      {hasSearched
                        ? "No videos found for that search."
                        : "Search for any topic, lecture, or podcast."}
                    </p>
                    <p className="mt-1 text-[12.5px] text-[var(--fg-muted)]">
                      {hasSearched
                        ? "Try different keywords or paste a direct YouTube link."
                        : "Pick multiple videos across searches to build your project."}
                    </p>
                  </div>
                ) : filteredResults.length === 0 ? (
                  <div className="py-16 text-center">
                    <p className="text-[13.5px] text-[var(--fg-secondary)]">
                      No results match the current filters.
                    </p>
                    <button
                      type="button"
                      onClick={() => {
                        setDiscoverFilter("all");
                        setDiscoverDuration("all");
                      }}
                      className="mt-3 h-8 px-3 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12.5px] text-[var(--fg-primary)] cursor-pointer"
                    >
                      Reset filters
                    </button>
                  </div>
                ) : viewMode === "grid" ? (
                  <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
                    {filteredResults.map((v) => {
                      const alreadyAdded = savedVideoIds.has(v.id);
                      const isAdding = addingIds.has(v.id);
                      const isSelected = selectedIds.has(v.id);
                      return (
                        <article
                          key={v.id}
                          className={`group flex flex-col rounded-xl p-2.5 bg-[var(--bg-surface)] transition-colors ring-1 ${
                            isSelected
                              ? "ring-[var(--accent)] bg-[var(--bg-card-selected)]"
                              : "ring-[var(--border-subtle)] hover:ring-[var(--border-strong)]"
                          }`}
                        >
                          <div className="relative mb-2.5">
                            <button
                              type="button"
                              onClick={() => void openExternal(v.url)}
                              title="Open on YouTube"
                              className="block w-full cursor-pointer"
                            >
                              <VideoThumbnail
                                src={v.thumbnail_url}
                                duration={v.duration_label}
                                fill
                              />
                            </button>
                            {!alreadyAdded && (
                              <button
                                type="button"
                                aria-label={isSelected ? `Deselect ${v.title}` : `Select ${v.title}`}
                                onClick={() => toggleSelectResult(v.id)}
                                className={`absolute top-2 left-2 w-5 h-5 rounded flex items-center justify-center transition-opacity cursor-pointer ${
                                  isSelected
                                    ? "bg-[var(--accent)] text-white opacity-100"
                                    : "bg-black/65 text-white/80 opacity-0 group-hover:opacity-100"
                                }`}
                              >
                                {isSelected && <Check size={12} strokeWidth={2.5} />}
                              </button>
                            )}
                          </div>

                          <div className="flex-1 min-w-0 flex flex-col">
                            <button
                              type="button"
                              onClick={() => void openExternal(v.url)}
                              className="text-left text-[13.5px] font-medium text-[var(--fg-primary)] leading-snug line-clamp-2 cursor-pointer"
                            >
                              {v.title}
                            </button>
                            <div className="mt-1 text-[12px] text-[var(--fg-muted)] truncate">
                              {v.channel}
                            </div>
                            {v.description && (
                              <p className="mt-1.5 text-[12px] text-[var(--fg-secondary)] leading-relaxed line-clamp-2">
                                {v.description}
                              </p>
                            )}
                          </div>

                          <div className="mt-3 pt-2.5 border-t border-[var(--border-subtle)] flex items-center justify-between gap-2">
                            {alreadyAdded ? (
                              <>
                                <span className="text-[12px] font-medium text-[var(--success)] flex items-center gap-1">
                                  <Check size={13} /> In project
                                </span>
                                {justAddedId === v.id ? (
                                  <button
                                    onClick={() => setTab("ask")}
                                    className="h-7 px-2 rounded-md text-[12px] text-[var(--accent-text)] hover:bg-[var(--accent-soft)] flex items-center gap-1 cursor-pointer"
                                  >
                                    Ask <ArrowRight size={12} />
                                  </button>
                                ) : (
                                  <button
                                    onClick={() => setTab("library")}
                                    className="h-7 px-2 rounded-md text-[12px] text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] cursor-pointer"
                                  >
                                    View
                                  </button>
                                )}
                              </>
                            ) : (
                              <>
                                <button
                                  type="button"
                                  onClick={() => toggleSelectResult(v.id)}
                                  className="text-[12px] text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                                >
                                  {isSelected ? "Selected" : "Select"}
                                </button>
                                <button
                                  disabled={isAdding || batchAdding}
                                  onClick={() => void handleAddVideo(v)}
                                  className="h-7 px-3 rounded-md bg-[var(--bg-active)] hover:bg-[var(--bg-primary)] hover:text-[var(--fg-primary-btn)] text-[var(--fg-primary)] text-[12px] font-medium disabled:opacity-50 flex items-center gap-1.5 transition-colors cursor-pointer"
                                >
                                  {isAdding && <Loader2 size={12} className="animate-spin" />}
                                  {isAdding ? "Adding…" : "Add"}
                                </button>
                              </>
                            )}
                          </div>
                        </article>
                      );
                    })}
                  </div>
                ) : (
                  <div className="divide-y divide-[var(--border-subtle)]">
                    {filteredResults.map((v) => {
                      const alreadyAdded = savedVideoIds.has(v.id);
                      const isAdding = addingIds.has(v.id);
                      const isSelected = selectedIds.has(v.id);
                      return (
                        <div key={v.id} className="py-3.5 flex items-center gap-3.5 group">
                          <div className="w-5 shrink-0 flex justify-center">
                            {!alreadyAdded && (
                              <button
                                type="button"
                                aria-label={isSelected ? `Deselect ${v.title}` : `Select ${v.title}`}
                                onClick={() => toggleSelectResult(v.id)}
                                className={`w-4 h-4 rounded flex items-center justify-center ring-1 transition-colors cursor-pointer ${
                                  isSelected
                                    ? "bg-[var(--accent)] ring-[var(--accent)] text-white"
                                    : "ring-[var(--border-strong)] hover:ring-[var(--fg-secondary)]"
                                }`}
                              >
                                {isSelected && <Check size={11} strokeWidth={2.5} />}
                              </button>
                            )}
                          </div>

                          <button
                            type="button"
                            onClick={() => void openExternal(v.url)}
                            title="Open on YouTube"
                            className="cursor-pointer shrink-0"
                          >
                            <VideoThumbnail src={v.thumbnail_url} duration={v.duration_label} />
                          </button>

                          <div className="min-w-0 flex-1">
                            <button
                              type="button"
                              onClick={() => void openExternal(v.url)}
                              className="text-left text-[14px] font-medium text-[var(--fg-primary)] leading-snug line-clamp-1 cursor-pointer"
                            >
                              {v.title}
                            </button>
                            <div className="mt-0.5 text-[12px] text-[var(--fg-muted)] truncate">
                              {v.channel}
                            </div>
                            {v.description && (
                              <p className="mt-1 text-[12px] text-[var(--fg-secondary)] line-clamp-2 leading-relaxed">
                                {v.description}
                              </p>
                            )}
                          </div>

                          <div className="shrink-0 flex items-center gap-2">
                            {alreadyAdded ? (
                              <span className="h-8 px-3 rounded-lg bg-[var(--success-soft)] text-[var(--success)] text-[12px] font-medium flex items-center gap-1.5">
                                <Check size={13} /> In project
                              </span>
                            ) : (
                              <button
                                disabled={isAdding || batchAdding}
                                onClick={() => void handleAddVideo(v)}
                                className="h-8 px-3.5 rounded-lg bg-[var(--bg-active)] hover:bg-[var(--bg-primary)] hover:text-[var(--fg-primary-btn)] text-[var(--fg-primary)] text-[12.5px] font-medium disabled:opacity-50 flex items-center gap-1.5 transition-colors cursor-pointer"
                              >
                                {isAdding && <Loader2 size={13} className="animate-spin" />}
                                {isAdding ? "Adding…" : "Add"}
                              </button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}

                {!searching &&
                  filteredResults.length > 0 &&
                  results.length >= searchLimit &&
                  searchLimit < 50 && (
                    <div className="pt-6 pb-2 flex justify-center">
                      <button
                        type="button"
                        disabled={loadingMore}
                        onClick={() => void handleLoadMoreResults()}
                        className="h-9 px-4 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[13px] text-[var(--fg-primary)] flex items-center gap-2 disabled:opacity-60 cursor-pointer"
                      >
                        {loadingMore && <Loader2 size={14} className="animate-spin" />}
                        {loadingMore ? "Loading more…" : "Load more results"}
                      </button>
                    </div>
                  )}
              </div>
            </div>
          </div>
        )}

        {tab === "library" && (
          <div className="flex-1 min-h-0 flex flex-col px-8 pt-7">
            <div className="max-w-[1120px] w-full mx-auto flex flex-col min-h-0 flex-1">
              <header className="mb-5 flex flex-wrap items-baseline justify-between gap-4">
                <div>
                  <h1 className="text-[22px] font-semibold tracking-[-0.025em] text-[var(--fg-primary)]">
                    Library
                  </h1>
                  <p className="mt-1 text-[13px] text-[var(--fg-secondary)]">
                    {boot.videos.length} {boot.videos.length === 1 ? "video" : "videos"} saved in{" "}
                    <span className="text-[var(--fg-primary)] font-medium">{activeCollection?.name}</span>.
                  </p>
                </div>
                <button
                  onClick={() => setTab("discover")}
                  className="h-8 px-3 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12.5px] text-[var(--fg-primary)] flex items-center gap-1.5 cursor-pointer"
                >
                  <Search size={13} /> Add more videos
                </button>
              </header>

              {boot.videos.length > 0 && (
                <div className="mb-4 flex flex-wrap items-center gap-2 pb-3 border-b border-[var(--border-subtle)]">
                  <div className="relative flex-1 min-w-[200px]">
                    <Search
                      size={14}
                      className="absolute left-3 top-1/2 -translate-y-1/2 text-[var(--fg-muted)]"
                    />
                    <input
                      type="text"
                      value={libraryQuery}
                      onChange={(e) => setLibraryQuery(e.target.value)}
                      placeholder="Filter saved videos…"
                      className="w-full h-8 pl-8 pr-7 rounded-lg bg-[var(--bg-input)] text-[12.5px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                    />
                    {libraryQuery && (
                      <button
                        type="button"
                        aria-label="Clear filter"
                        onClick={() => setLibraryQuery("")}
                        className="absolute right-2 top-1/2 -translate-y-1/2 text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                      >
                        <X size={12} />
                      </button>
                    )}
                  </div>

                  <select
                    aria-label="Filter library by duration"
                    value={libraryDuration}
                    onChange={(e) => setLibraryDuration(e.target.value as DurationFilter)}
                    className="h-8 px-2.5 rounded-lg bg-[var(--bg-input)] text-[12px] text-[var(--fg-body)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)] cursor-pointer"
                  >
                    <option value="all">Any length</option>
                    <option value="short">&lt; 10 min</option>
                    <option value="medium">10–30 min</option>
                    <option value="long">&gt; 30 min</option>
                  </select>

                  <select
                    aria-label="Sort saved videos"
                    value={librarySort}
                    onChange={(e) => setLibrarySort(e.target.value as LibrarySort)}
                    className="h-8 px-2.5 rounded-lg bg-[var(--bg-input)] text-[12px] text-[var(--fg-body)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)] cursor-pointer"
                  >
                    <option value="recent">Recent</option>
                    <option value="title">Title (A–Z)</option>
                    <option value="shortest">Shortest first</option>
                    <option value="longest">Longest first</option>
                  </select>

                  <button
                    type="button"
                    onClick={() => setShowGlobalSearch((v) => !v)}
                    className={`h-8 px-2.5 rounded-lg text-[12px] flex items-center gap-1.5 ring-1 transition-colors cursor-pointer ${
                      showGlobalSearch
                        ? "bg-[var(--accent-soft)] text-[var(--accent-text)] ring-[var(--accent-ring)]"
                        : "bg-[var(--bg-input)] text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] ring-[var(--border-default)]"
                    }`}
                  >
                    <Search size={12} /> Search inside transcripts
                  </button>

                  <div className="inline-flex rounded-lg bg-[var(--bg-subtle)] p-0.5">
                    <button
                      type="button"
                      aria-label="Grid view"
                      title="Grid view"
                      onClick={() => setViewMode("grid")}
                      className={`h-7 w-7 rounded-md flex items-center justify-center cursor-pointer ${
                        viewMode === "grid"
                          ? "bg-[var(--bg-canvas)] text-[var(--fg-primary)] shadow-sm"
                          : "text-[var(--fg-muted)] hover:text-[var(--fg-primary)]"
                      }`}
                    >
                      <LayoutGrid size={14} />
                    </button>
                    <button
                      type="button"
                      aria-label="List view"
                      title="List view"
                      onClick={() => setViewMode("list")}
                      className={`h-7 w-7 rounded-md flex items-center justify-center cursor-pointer ${
                        viewMode === "list"
                          ? "bg-[var(--bg-canvas)] text-[var(--fg-primary)] shadow-sm"
                          : "text-[var(--fg-muted)] hover:text-[var(--fg-primary)]"
                      }`}
                    >
                      <List size={14} />
                    </button>
                  </div>

                  {filteredLibrary.length > 0 && (
                    <div className="w-full flex flex-wrap items-center justify-between gap-2 pt-2">
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={toggleSelectAllLibrary}
                          className="h-7 px-2.5 rounded-md bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12px] text-[var(--fg-primary)] cursor-pointer"
                        >
                          {filteredLibrary.every((v) => librarySelectedIds.has(v.video_id))
                            ? "Clear selection"
                            : `Select all (${filteredLibrary.length})`}
                        </button>
                        {librarySelectedIds.size > 0 && (
                          <span className="text-[12px] text-[var(--fg-muted)]">
                            {librarySelectedIds.size} selected
                          </span>
                        )}
                      </div>

                      {librarySelectedIds.size > 0 &&
                        (confirmBulkDelete ? (
                          <div className="flex items-center gap-2">
                            <span className="text-[12px] text-[var(--danger)] font-medium">
                              Remove {librarySelectedIds.size}{" "}
                              {librarySelectedIds.size === 1 ? "video" : "videos"}?
                            </span>
                            <button
                              type="button"
                              disabled={bulkDeleting}
                              onClick={() => void handleBulkDeleteLibrary()}
                              className="h-7 px-3 rounded-md bg-[var(--danger)] text-white text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-60 cursor-pointer"
                            >
                              {bulkDeleting && <Loader2 size={12} className="animate-spin" />}
                              Confirm remove
                            </button>
                            <button
                              type="button"
                              disabled={bulkDeleting}
                              onClick={() => setConfirmBulkDelete(false)}
                              className="h-7 px-2.5 rounded-md bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12px] text-[var(--fg-primary)] cursor-pointer"
                            >
                              Cancel
                            </button>
                          </div>
                        ) : (
                          <div className="flex flex-wrap items-center gap-2">
                            {boot.projects.length > 1 && (
                              <div className="flex items-center gap-1.5">
                                <select
                                  aria-label="Target project"
                                  value={moveTargetProjectId}
                                  onChange={(e) => setMoveTargetProjectId(e.target.value)}
                                  className="h-7 px-2 rounded-md bg-[var(--bg-input)] text-[11.5px] text-[var(--fg-primary)] ring-1 ring-[var(--border-default)] cursor-pointer"
                                >
                                  <option value="">Move/Copy to…</option>
                                  {boot.projects
                                    .filter((p) => p.id !== boot.active_project_id)
                                    .map((p) => (
                                      <option key={p.id} value={p.id}>
                                        {p.name}
                                      </option>
                                    ))}
                                </select>
                                {moveTargetProjectId && (
                                  <>
                                    <button
                                      type="button"
                                      disabled={movingBulk}
                                      onClick={() => void handleBulkMoveOrCopy(true)}
                                      className="h-7 px-2.5 rounded-md bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[11.5px] text-[var(--fg-primary)] cursor-pointer"
                                    >
                                      Move
                                    </button>
                                    <button
                                      type="button"
                                      disabled={movingBulk}
                                      onClick={() => void handleBulkMoveOrCopy(false)}
                                      className="h-7 px-2.5 rounded-md bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[11.5px] text-[var(--fg-primary)] cursor-pointer"
                                    >
                                      Copy
                                    </button>
                                  </>
                                )}
                              </div>
                            )}
                            <button
                              type="button"
                              onClick={() => setConfirmBulkDelete(true)}
                              className="h-7 px-3 rounded-md bg-[var(--danger-soft)] hover:bg-[var(--danger)] hover:text-white text-[var(--danger)] text-[12px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer"
                            >
                              <Trash2 size={12} /> Remove selected ({librarySelectedIds.size})
                            </button>
                          </div>
                        ))}
                    </div>
                  )}

                  {showGlobalSearch && (
                    <div className="w-full pt-2 space-y-2">
                      <form onSubmit={(e) => void handleGlobalTranscriptSearch(e)} className="flex gap-2">
                        <input
                          type="text"
                          value={globalQuery}
                          onChange={(e) => setGlobalQuery(e.target.value)}
                          placeholder="Search exact words across all transcripts in this project…"
                          className="flex-1 h-8 px-3 rounded-lg bg-[var(--bg-input)] text-[12.5px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                        />
                        <button
                          type="submit"
                          disabled={searchingGlobal || !globalQuery.trim()}
                          className="h-8 px-3 rounded-lg bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] text-[12px] font-medium disabled:opacity-50 cursor-pointer"
                        >
                          {searchingGlobal ? "Searching…" : "Find"}
                        </button>
                      </form>
                      {globalHits.length > 0 && (
                        <div className="max-h-52 overflow-y-auto rounded-xl bg-[var(--bg-surface)] ring-1 ring-[var(--border-subtle)] divide-y divide-[var(--border-subtle)]">
                          {globalHits.map((h, i) => (
                            <button
                              key={`${h.video_id}-${i}`}
                              type="button"
                              onClick={() => {
                                const target = boot.videos.find((v) => v.video_id === h.video_id);
                                if (target) {
                                  void handleViewTranscript(target).then(() =>
                                    setTranscriptQuery(globalQuery.trim()),
                                  );
                                }
                              }}
                              className="w-full px-3 py-2 text-left hover:bg-[var(--bg-subtle)] cursor-pointer"
                            >
                              <div className="flex items-center justify-between gap-2 text-[11.5px]">
                                <span className="font-medium text-[var(--fg-primary)] truncate">
                                  {h.video_title}
                                </span>
                                <span className="text-[var(--accent-text)] tabular-nums shrink-0">
                                  {formatDuration(h.start_secs)}
                                </span>
                              </div>
                              <div className="mt-0.5 text-[12px] text-[var(--fg-secondary)] line-clamp-2">
                                {h.text}
                              </div>
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                  )}
                </div>
              )}

              <div className="flex-1 overflow-y-auto -mx-2 pl-2 pr-3 pb-8">
                {boot.videos.length === 0 ? (
                  <div className="min-h-full flex flex-col items-center justify-center pb-20 text-center">
                    <p className="text-[14.5px] font-medium text-[var(--fg-primary)]">
                      No videos in this project yet
                    </p>
                    <p className="mt-1 text-[12.5px] text-[var(--fg-muted)]">
                      Search YouTube in Discover and add videos to start building your library.
                    </p>
                    <button
                      onClick={() => setTab("discover")}
                      className="mt-5 h-9 px-4 rounded-lg bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] text-[13px] font-medium hover:bg-[var(--bg-primary-hover)] cursor-pointer"
                    >
                      Go to Discover
                    </button>
                  </div>
                ) : filteredLibrary.length === 0 ? (
                  <div className="py-16 text-center">
                    <p className="text-[13.5px] text-[var(--fg-secondary)]">
                      No saved videos match your filter.
                    </p>
                    <button
                      onClick={() => {
                        setLibraryQuery("");
                        setLibraryDuration("all");
                      }}
                      className="mt-3 h-8 px-3 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12.5px] text-[var(--fg-primary)] cursor-pointer"
                    >
                      Clear filters
                    </button>
                  </div>
                ) : viewMode === "grid" ? (
                  <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
                    {filteredLibrary.map((v) => {
                      const confirming = confirmDeleteVideoId === v.video_id;
                      const isSelected = librarySelectedIds.has(v.video_id);
                      const thumb = `https://i.ytimg.com/vi/${v.video_id}/mqdefault.jpg`;
                      const dur = v.duration_secs ? formatDuration(v.duration_secs) : "";
                      return (
                        <article
                          key={v.video_id}
                          className={`group flex flex-col rounded-xl p-2.5 bg-[var(--bg-surface)] ring-1 transition-colors ${
                            isSelected
                              ? "ring-[var(--accent)] bg-[var(--accent-soft)]"
                              : "ring-[var(--border-subtle)] hover:ring-[var(--border-strong)]"
                          }`}
                        >
                          <div className="relative w-full mb-2.5">
                            <button
                              type="button"
                              aria-label={isSelected ? `Deselect ${v.title}` : `Select ${v.title}`}
                              onClick={() => toggleSelectLibrary(v.video_id)}
                              className={`absolute top-2 left-2 z-10 w-5 h-5 rounded-md flex items-center justify-center transition-colors cursor-pointer ${
                                isSelected
                                  ? "bg-[var(--accent)] text-white"
                                  : "bg-black/60 text-transparent hover:bg-black/80 ring-1 ring-white/40"
                              }`}
                            >
                              <Check size={12} strokeWidth={3} />
                            </button>
                            <button
                              type="button"
                              onClick={() => void handleViewTranscript(v)}
                              className="block w-full cursor-pointer"
                            >
                              <VideoThumbnail src={thumb} duration={dur} fill />
                            </button>
                          </div>
                          <div className="flex-1 min-w-0">
                            <button
                              type="button"
                              onClick={() => void handleViewTranscript(v)}
                              className="text-left text-[13.5px] font-medium text-[var(--fg-primary)] leading-snug line-clamp-2 cursor-pointer"
                            >
                              {v.title}
                            </button>
                            <div className="mt-1 text-[12px] text-[var(--fg-muted)] truncate">
                              {v.channel || "YouTube"}
                            </div>
                          </div>
                          <div className="mt-3 pt-2.5 border-t border-[var(--border-subtle)] flex items-center justify-between gap-2">
                            <div className="flex items-center gap-3">
                              <button
                                type="button"
                                onClick={() => void handleViewTranscript(v)}
                                className="text-[12px] text-[var(--accent-text)] hover:text-[var(--accent-text-hover)] cursor-pointer"
                              >
                                Transcript
                              </button>
                              <button
                                type="button"
                                aria-label={`Open ${v.title} on YouTube`}
                                title="Open on YouTube"
                                onClick={() => void openExternal(v.url)}
                                className="text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                              >
                                <ExternalLink size={12} />
                              </button>
                            </div>
                            {confirming ? (
                              <div className="flex items-center gap-1.5">
                                <button
                                  onClick={() => void handleDeleteVideo(v.video_id)}
                                  className="text-[12px] font-medium text-[var(--danger)] hover:underline cursor-pointer"
                                >
                                  Remove
                                </button>
                                <button
                                  aria-label="Cancel remove"
                                  onClick={() => setConfirmDeleteVideoId(null)}
                                  className="text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                                >
                                  <X size={12} />
                                </button>
                              </div>
                            ) : (
                              <button
                                aria-label={`Remove ${v.title}`}
                                title="Remove from project"
                                onClick={() => setConfirmDeleteVideoId(v.video_id)}
                                className="text-[var(--fg-muted)] hover:text-[var(--danger)] cursor-pointer"
                              >
                                <Trash2 size={13} />
                              </button>
                            )}
                          </div>
                        </article>
                      );
                    })}
                  </div>
                ) : (
                  <div className="divide-y divide-[var(--border-subtle)]">
                    {filteredLibrary.map((v) => {
                      const confirming = confirmDeleteVideoId === v.video_id;
                      const isSelected = librarySelectedIds.has(v.video_id);
                      const thumb = `https://i.ytimg.com/vi/${v.video_id}/mqdefault.jpg`;
                      const dur = v.duration_secs ? formatDuration(v.duration_secs) : "";
                      return (
                        <div key={v.video_id} className="py-3 flex items-center gap-3 group">
                          <button
                            type="button"
                            aria-label={isSelected ? `Deselect ${v.title}` : `Select ${v.title}`}
                            onClick={() => toggleSelectLibrary(v.video_id)}
                            className={`w-5 h-5 rounded-md flex items-center justify-center shrink-0 transition-colors cursor-pointer ${
                              isSelected
                                ? "bg-[var(--accent)] text-white"
                                : "bg-[var(--bg-subtle)] text-transparent ring-1 ring-[var(--border-strong)] hover:ring-[var(--accent)]"
                            }`}
                          >
                            <Check size={12} strokeWidth={3} />
                          </button>
                          <button
                            type="button"
                            onClick={() => void handleViewTranscript(v)}
                            className="shrink-0 cursor-pointer"
                          >
                            <VideoThumbnail src={thumb} duration={dur} />
                          </button>
                          <button
                            type="button"
                            onClick={() => void handleViewTranscript(v)}
                            className="flex-1 min-w-0 text-left cursor-pointer"
                          >
                            <div className="text-[14px] font-medium text-[var(--fg-primary)] line-clamp-1">
                              {v.title}
                            </div>
                            <div className="mt-0.5 text-[12px] text-[var(--fg-muted)] truncate">
                              {v.channel || "YouTube"}
                              {dur ? ` · ${dur}` : ""}
                            </div>
                          </button>
                          <div className="shrink-0 flex items-center gap-2">
                            <button
                              type="button"
                              onClick={() => void handleViewTranscript(v)}
                              className="h-8 px-3 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12px] text-[var(--fg-primary)] cursor-pointer"
                            >
                              Transcript
                            </button>
                            {confirming ? (
                              <div className="flex items-center gap-1.5">
                                <button
                                  onClick={() => void handleDeleteVideo(v.video_id)}
                                  className="text-[12px] font-medium text-[var(--danger)] hover:underline cursor-pointer"
                                >
                                  Remove
                                </button>
                                <button
                                  aria-label="Cancel remove"
                                  onClick={() => setConfirmDeleteVideoId(null)}
                                  className="text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                                >
                                  <X size={12} />
                                </button>
                              </div>
                            ) : (
                              <button
                                aria-label={`Remove ${v.title}`}
                                title="Remove from project"
                                onClick={() => setConfirmDeleteVideoId(v.video_id)}
                                className="w-8 h-8 rounded-lg flex items-center justify-center text-[var(--fg-muted)] hover:text-[var(--danger)] hover:bg-[var(--danger-soft)] cursor-pointer"
                              >
                                <Trash2 size={13} />
                              </button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            </div>
          </div>
        )}

        {tab === "ask" && (
          <div className="flex-1 min-h-0 flex">
            <div className="flex-1 min-w-0 flex flex-col">
              <div className="h-14 px-8 flex items-center justify-between gap-3 border-b border-[var(--border-subtle)] shrink-0">
                <div className="flex items-center gap-2.5 min-w-0">
                  <h1 className="text-[15px] font-semibold tracking-[-0.01em]">Ask</h1>
                  {activeCollection && (
                    <span className="text-[12px] text-[var(--fg-muted)] truncate">
                      / {activeCollection.name}
                    </span>
                  )}
                  {boot.remember_chat && boot.chat_sessions.length > 0 && (
                    <div className="flex items-center gap-1 ml-2">
                      <select
                        aria-label="Conversation session"
                        value={activeSessionId ?? boot.chat_sessions[0]?.id ?? ""}
                        onChange={(e) => void handleSwitchSession(e.target.value)}
                        className="h-7 max-w-[180px] px-2 rounded-md bg-[var(--bg-subtle)] text-[12px] text-[var(--fg-primary)] ring-1 ring-[var(--border-subtle)] cursor-pointer"
                      >
                        {boot.chat_sessions.map((s) => (
                          <option key={s.id} value={s.id}>
                            {s.title}
                          </option>
                        ))}
                      </select>
                      {activeSessionId && (
                        <button
                          type="button"
                          title="Delete conversation"
                          aria-label="Delete conversation"
                          onClick={() => void handleDeleteChatSession(activeSessionId)}
                          className="w-7 h-7 rounded-md flex items-center justify-center text-[var(--fg-muted)] hover:text-[var(--danger)] hover:bg-[var(--danger-soft)] cursor-pointer"
                        >
                          <Trash2 size={12} />
                        </button>
                      )}
                    </div>
                  )}
                  <button
                    type="button"
                    onClick={() => void handleNewChatSession()}
                    className="h-7 px-2.5 rounded-md bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12px] text-[var(--fg-primary)] shrink-0 cursor-pointer"
                  >
                    + New chat
                  </button>
                </div>
                <div className="flex items-center gap-1.5">
                  <div className="relative" ref={aiPopoverRef}>
                    <button
                      type="button"
                      onClick={() => {
                        const next = !aiPopoverOpen;
                        setAiPopoverOpen(next);
                        if (next && boot) {
                          if (boot.default_provider) {
                            if (!quickProviderModels[boot.default_provider]) {
                              void loadQuickModelsForActive(undefined, boot.default_provider);
                            }
                          } else {
                            const aid = boot.default_agent ?? boot.agents[0]?.id;
                            if (aid) {
                              setQuickModelDraft(boot.agent_models[aid] ?? "");
                              if (!quickAgentModels[aid]) {
                                void loadQuickModelsForActive(aid, undefined);
                              }
                            }
                          }
                        }
                      }}
                      title="Switch AI, model, or effort"
                      className="h-8 px-2.5 rounded-md bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12px] text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] flex items-center gap-1.5 max-w-[230px] cursor-pointer"
                    >
                      <span
                        className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                          hasAiReady ? "bg-[var(--success)]" : "bg-[var(--warning)]"
                        }`}
                      />
                      <span className="truncate">{activeAiLabel}</span>
                      <ChevronDown size={12} className="shrink-0 opacity-70" />
                    </button>

                    {aiPopoverOpen && (
                      <div className="absolute right-0 mt-1.5 w-[290px] max-h-[420px] overflow-y-auto rounded-xl bg-[var(--bg-popover)] ring-1 ring-[var(--border-default)] shadow-xl p-3 space-y-3 z-50">
                        <div className="space-y-1">
                          <div className="text-[11px] font-medium text-[var(--fg-muted)] px-1">
                            Switch AI
                          </div>
                          {boot.agents.map((a) => {
                            const active =
                              !boot.default_provider &&
                              (boot.default_agent ?? boot.agents[0]?.id) === a.id;
                            return (
                              <button
                                key={a.id}
                                type="button"
                                onClick={() => void handleQuickSwitchAgent(a.id)}
                                className={`w-full h-7 px-2 rounded-md flex items-center justify-between text-[12px] cursor-pointer ${
                                  active
                                    ? "bg-[var(--bg-active)] text-[var(--fg-primary)] font-medium"
                                    : "text-[var(--fg-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--fg-primary)]"
                                }`}
                              >
                                <span>{a.name}</span>
                                {active && <Check size={12} className="text-[var(--accent-text)]" />}
                              </button>
                            );
                          })}
                          {boot.providers.map((p) => {
                            const active = boot.default_provider === p.id;
                            return (
                              <button
                                key={p.id}
                                type="button"
                                onClick={() => void handleQuickSwitchProvider(p.id)}
                                className={`w-full h-7 px-2 rounded-md flex items-center justify-between text-[12px] cursor-pointer ${
                                  active
                                    ? "bg-[var(--bg-active)] text-[var(--fg-primary)] font-medium"
                                    : "text-[var(--fg-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--fg-primary)]"
                                }`}
                              >
                                <span className="truncate">{p.name}</span>
                                {active && <Check size={12} className="text-[var(--accent-text)]" />}
                              </button>
                            );
                          })}
                        </div>

                        {boot.default_provider ? (
                          <div className="pt-2 border-t border-[var(--border-subtle)] space-y-1.5">
                            <div className="text-[11px] font-medium text-[var(--fg-muted)] px-1">
                              Model
                            </div>
                            <select
                              aria-label="Quick provider model"
                              value={boot.default_model ?? ""}
                              onChange={(e) =>
                                void handleQuickProviderModel(boot.default_provider!, e.target.value)
                              }
                              className="w-full h-8 px-2 rounded-md bg-[var(--bg-canvas)] text-[12px] text-[var(--fg-primary)] ring-1 ring-[var(--border-default)] cursor-pointer"
                            >
                              {(quickProviderModels[boot.default_provider] ?? []).length === 0 ? (
                                <option value={boot.default_model ?? ""}>
                                  {loadingQuickModels
                                    ? "Loading models…"
                                    : boot.default_model || "Default model"}
                                </option>
                              ) : (
                                (quickProviderModels[boot.default_provider] ?? []).map((m) => (
                                  <option key={m.id} value={m.id}>
                                    {m.name || m.id}
                                  </option>
                                ))
                              )}
                            </select>
                          </div>
                        ) : (
                          (() => {
                            const aid = boot.default_agent ?? boot.agents[0]?.id;
                            if (!aid) return null;
                            const liveList = quickAgentModels[aid] ?? [];
                            const efforts = AGENT_EFFORT_LEVELS[aid] ?? [];
                            const currentEffort = boot.agent_efforts[aid] ?? "";
                            return (
                              <div className="pt-2 border-t border-[var(--border-subtle)] space-y-2">
                                <div className="space-y-1">
                                  <div className="text-[11px] font-medium text-[var(--fg-muted)] px-1">
                                    Model
                                  </div>
                                  {liveList.length > 0 ? (
                                    <select
                                      aria-label="Quick agent model"
                                      value={boot.agent_models[aid] ?? ""}
                                      onChange={(e) =>
                                        void handleQuickAgentModel(aid, e.target.value)
                                      }
                                      className="w-full h-8 px-2 rounded-md bg-[var(--bg-canvas)] text-[12px] text-[var(--fg-primary)] ring-1 ring-[var(--border-default)] cursor-pointer"
                                    >
                                      <option value="">Agent default</option>
                                      {liveList.map((m) => (
                                        <option key={m.id} value={m.id}>
                                          {m.label && m.id.includes("/")
                                            ? m.id
                                            : m.label || m.id}
                                        </option>
                                      ))}
                                    </select>
                                  ) : (
                                    <div className="flex items-center gap-1">
                                      <input
                                        type="text"
                                        value={quickModelDraft}
                                        onChange={(e) => setQuickModelDraft(e.target.value)}
                                        placeholder={
                                          loadingQuickModels ? "Loading…" : "Model ID (optional)"
                                        }
                                        className="flex-1 h-7 px-2 rounded-md bg-[var(--bg-canvas)] text-[11.5px] text-[var(--fg-primary)] ring-1 ring-[var(--border-default)] focus:outline-none"
                                      />
                                      <button
                                        type="button"
                                        onClick={() => void handleQuickAgentModel(aid, quickModelDraft)}
                                        className="h-7 px-2 rounded-md bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[11.5px] text-[var(--fg-primary)] cursor-pointer"
                                      >
                                        Set
                                      </button>
                                    </div>
                                  )}
                                </div>
                                {efforts.length > 0 && (
                                  <div className="space-y-1">
                                    <div className="text-[11px] font-medium text-[var(--fg-muted)] px-1">
                                      Effort
                                    </div>
                                    <select
                                      aria-label="Quick reasoning effort"
                                      value={currentEffort}
                                      onChange={(e) =>
                                        void handleQuickAgentEffort(aid, e.target.value)
                                      }
                                      className="w-full h-8 px-2 rounded-md bg-[var(--bg-canvas)] text-[12px] text-[var(--fg-primary)] ring-1 ring-[var(--border-default)] cursor-pointer"
                                    >
                                      <option value="">Agent default</option>
                                      {efforts.map((lvl) => (
                                        <option key={lvl} value={lvl}>
                                          {lvl}
                                        </option>
                                      ))}
                                    </select>
                                  </div>
                                )}
                              </div>
                            );
                          })()
                        )}

                        <div className="pt-2 border-t border-[var(--border-subtle)]">
                          <button
                            type="button"
                            onClick={() => {
                              setAiPopoverOpen(false);
                              setTab("settings");
                            }}
                            className="w-full h-7 px-2 rounded-md text-left text-[11.5px] text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)] cursor-pointer"
                          >
                            Manage AI & Services in Settings…
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                  {thread.length > 0 && (
                    <button
                      onClick={() => void handleClearChat()}
                      className="h-8 px-2.5 rounded-md text-[12px] text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)] cursor-pointer"
                    >
                      Clear
                    </button>
                  )}
                  <button
                    onClick={() => setShowSources((v) => !v)}
                    aria-label="Toggle sources panel"
                    className={`h-8 px-2.5 rounded-md flex items-center gap-1.5 text-[12.5px] transition-colors cursor-pointer ${
                      showSources
                        ? "bg-[var(--bg-active)] text-[var(--fg-primary)]"
                        : "text-[var(--fg-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--fg-primary)]"
                    }`}
                  >
                    <PanelRight size={14} />
                    <span>
                      {boot.videos.length} {boot.videos.length === 1 ? "source" : "sources"}
                    </span>
                  </button>
                </div>
              </div>

              <div className="flex-1 overflow-y-auto px-8 py-8">
                <div
                  className={`max-w-[700px] mx-auto space-y-6 ${
                    !hasAiReady || (thread.length === 0 && !asking)
                      ? "min-h-full flex flex-col justify-center"
                      : ""
                  }`}
                >
                  {!hasAiReady ? (
                    <div className="py-16 text-center">
                      <p className="text-[15px] font-medium text-[var(--fg-primary)]">
                        Connect an AI to start asking questions
                      </p>
                      <p className="mt-1.5 text-[13px] text-[var(--fg-secondary)]">
                        Use a local agent on your computer or connect a cloud service.
                      </p>
                      <button
                        onClick={() => setTab("settings")}
                        className="mt-5 h-9 px-4 rounded-lg bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] text-[13px] font-medium hover:bg-[var(--bg-primary-hover)] cursor-pointer"
                      >
                        Set up AI
                      </button>
                    </div>
                  ) : thread.length === 0 && !asking ? (
                    <div className="py-14 text-center">
                      <p className="text-[15px] font-medium text-[var(--fg-primary)]">
                        {boot.videos.length === 0
                          ? "No videos in this collection yet"
                          : "Ask anything across your videos"}
                      </p>
                      <p className="mt-1.5 text-[13px] text-[var(--fg-muted)]">
                        {boot.videos.length === 0
                          ? "Add a few videos in Discover and come back here."
                          : "Answers include clickable timestamps straight to the right moment."}
                      </p>
                      {boot.videos.length === 0 ? (
                        <button
                          onClick={() => setTab("discover")}
                          className="mt-5 h-9 px-4 rounded-lg bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] text-[13px] font-medium hover:bg-[var(--bg-primary-hover)] cursor-pointer"
                        >
                          Go to Discover
                        </button>
                      ) : (
                        <div className="mt-6 flex flex-wrap justify-center gap-2">
                          {STARTER_PROMPTS.map((p) => (
                            <button
                              key={p}
                              onClick={() => void handleAsk(p)}
                              className="h-8 px-3 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12.5px] text-[var(--fg-body)] transition-colors cursor-pointer"
                            >
                              {p}
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                  ) : (
                    <>
                      {thread.map((msg, idx) => (
                        <div key={idx}>
                          {msg.role === "user" ? (
                            <div className="flex justify-end">
                              <div className="max-w-[85%] px-4 py-2.5 rounded-2xl bg-[var(--bg-surface-hover)] text-[14px] text-[var(--fg-primary)] leading-relaxed select-text">
                                {msg.content}
                              </div>
                            </div>
                          ) : (
                            <div className="space-y-3">
                              <MarkdownAnswer
                                content={msg.content}
                                videoTitles={videoTitles}
                                onOpenTimestamp={openTimestamp}
                                onOpenExternal={(url) => void openExternal(url)}
                              />
                              <div className="flex items-center justify-between gap-3 pt-1">
                                <div className="flex flex-wrap gap-1.5 min-w-0">
                                  {(msg.citations ?? []).slice(0, 6).map((c, ci) => (
                                    <button
                                      key={`${c.video_id}-${ci}`}
                                      onClick={() => openTimestamp(c.video_id, c.start_secs)}
                                      className="h-6 px-2 rounded-md bg-[var(--bg-subtle)] hover:bg-[var(--accent-soft)] text-[var(--accent-text-hover)] text-[11.5px] max-w-[260px] truncate transition-colors cursor-pointer"
                                    >
                                      {c.label}
                                    </button>
                                  ))}
                                </div>
                                <div className="flex items-center gap-1.5 shrink-0">
                                  {msg.reusedSession && (
                                    <span
                                      title="Reused conversation session without resending transcripts"
                                      className="h-5 px-1.5 rounded bg-[var(--bg-subtle)] text-[10.5px] text-[var(--fg-muted)] flex items-center"
                                    >
                                      Session reused
                                    </span>
                                  )}
                                  <button
                                    onClick={() => void handleCopyText(msg.content, "Answer copied")}
                                    aria-label="Copy answer"
                                    title="Copy answer"
                                    className="h-7 px-2 rounded-md text-[var(--fg-muted)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)] text-[11.5px] flex items-center gap-1 shrink-0 cursor-pointer"
                                  >
                                    <Copy size={12} /> Copy
                                  </button>
                                </div>
                              </div>
                            </div>
                          )}
                        </div>
                      ))}

                      {asking && (
                        <div className="flex items-center gap-2.5 text-[13px] text-[var(--fg-muted)]">
                          <Loader2 size={14} className="animate-spin text-[var(--accent-text)]" />
                          <span>
                            {!boot.default_provider && boot.remember_chat && thread.length > 2
                              ? "Thinking (reusing session)…"
                              : "Searching saved excerpts & thinking…"}
                          </span>
                        </div>
                      )}
                    </>
                  )}

                  {askError && (
                    <div className="px-3.5 py-2.5 rounded-lg bg-[var(--danger-soft)] text-[var(--danger)] text-[13px]">
                      {askError}
                    </div>
                  )}
                  <div ref={chatEndRef} />
                </div>
              </div>

              <div className="px-8 pb-6 pt-2 shrink-0">
                <form
                  onSubmit={(e) => {
                    e.preventDefault();
                    void handleAsk();
                  }}
                  className="max-w-[700px] mx-auto flex items-end gap-2 rounded-2xl bg-[var(--bg-input)] ring-1 ring-[var(--border-default)] focus-within:ring-[var(--accent)] pl-4 pr-2 py-2 transition-shadow"
                >
                  <textarea
                    ref={composerRef}
                    rows={1}
                    disabled={!hasAiReady || boot.videos.length === 0}
                    value={question}
                    onChange={(e) => setQuestion(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !e.shiftKey) {
                        e.preventDefault();
                        void handleAsk();
                      }
                    }}
                    placeholder={
                      !hasAiReady
                        ? "Set up an AI in Settings to ask questions…"
                        : boot.videos.length === 0
                          ? "Add videos in Discover first…"
                          : "Ask a question about your saved videos…"
                    }
                    className="flex-1 bg-transparent text-[13.5px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] resize-none focus:outline-none py-1.5 disabled:opacity-50"
                  />
                  <button
                    type="submit"
                    aria-label="Send question"
                    disabled={asking || !question.trim() || !hasAiReady || boot.videos.length === 0}
                    className="w-8 h-8 rounded-xl bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] hover:bg-[var(--bg-primary-hover)] disabled:opacity-30 flex items-center justify-center shrink-0 transition-opacity cursor-pointer"
                  >
                    {asking ? <Loader2 size={15} className="animate-spin" /> : <ArrowUp size={15} />}
                  </button>
                </form>
              </div>
            </div>

            {showSources && (
              <aside className="w-[292px] shrink-0 border-l border-[var(--border-subtle)] bg-[var(--bg-rail)] flex flex-col">
                <div className="h-14 px-4 flex items-center justify-between border-b border-[var(--border-subtle)]">
                  <span className="text-[12.5px] font-medium text-[var(--fg-secondary)] tabular-nums">
                    Sources ({boot.videos.filter((v) => !excludedSourceIds.has(v.video_id)).length}/
                    {boot.videos.length})
                  </span>
                  {boot.videos.length > 1 && (
                    <button
                      type="button"
                      onClick={() => {
                        const allIncluded = excludedSourceIds.size === 0;
                        if (allIncluded) {
                          setExcludedSourceIds(new Set(boot.videos.map((v) => v.video_id)));
                        } else {
                          setExcludedSourceIds(new Set());
                        }
                      }}
                      className="text-[11.5px] text-[var(--accent-text)] hover:underline cursor-pointer"
                    >
                      {excludedSourceIds.size === 0 ? "None" : "All"}
                    </button>
                  )}
                </div>
                <div className="flex-1 overflow-y-auto p-3 space-y-1">
                  {boot.videos.length === 0 ? (
                    <p className="px-2 py-4 text-[12.5px] text-[var(--fg-muted)]">
                      Saved videos appear here.
                    </p>
                  ) : (
                    boot.videos.map((v) => {
                      const confirming = confirmDeleteVideoId === v.video_id;
                      const included = !excludedSourceIds.has(v.video_id);
                      return (
                        <div
                          key={v.video_id}
                          className={`group p-2 rounded-lg hover:bg-[var(--bg-subtle)] transition-colors flex items-start gap-2 ${
                            included ? "" : "opacity-55"
                          }`}
                        >
                          <button
                            type="button"
                            aria-label={included ? `Exclude ${v.title}` : `Include ${v.title}`}
                            title={included ? "Included in Ask" : "Excluded from Ask"}
                            onClick={() =>
                              setExcludedSourceIds((prev) => {
                                const next = new Set(prev);
                                if (next.has(v.video_id)) next.delete(v.video_id);
                                else next.add(v.video_id);
                                return next;
                              })
                            }
                            className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center shrink-0 transition-colors cursor-pointer ${
                              included
                                ? "bg-[var(--accent)] text-white"
                                : "bg-transparent text-transparent ring-1 ring-[var(--border-strong)]"
                            }`}
                          >
                            <Check size={10} strokeWidth={3} />
                          </button>
                          <button
                            onClick={() => void handleViewTranscript(v)}
                            className="flex-1 min-w-0 text-left flex items-start gap-2.5 cursor-pointer"
                          >
                            <img
                              src={`https://i.ytimg.com/vi/${v.video_id}/mqdefault.jpg`}
                              alt=""
                              loading="lazy"
                              className="w-14 h-8 rounded object-cover shrink-0 bg-[var(--bg-subtle)] mt-0.5"
                            />
                            <div className="min-w-0 flex-1">
                              <div className="text-[12px] font-medium text-[var(--fg-primary)] leading-snug line-clamp-2">
                                {v.title}
                              </div>
                              <div className="mt-0.5 text-[10.5px] text-[var(--fg-muted)] truncate">
                                {v.channel || "YouTube"}
                                {v.duration_secs ? ` · ${formatDuration(v.duration_secs)}` : ""}
                              </div>
                            </div>
                          </button>
                          {confirming ? (
                            <div className="flex items-center gap-1 shrink-0 pt-0.5">
                              <button
                                onClick={() => void handleDeleteVideo(v.video_id)}
                                className="text-[11px] font-medium text-[var(--danger)] hover:underline cursor-pointer"
                              >
                                Remove
                              </button>
                              <button
                                aria-label="Cancel remove"
                                onClick={() => setConfirmDeleteVideoId(null)}
                                className="text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                              >
                                <X size={11} />
                              </button>
                            </div>
                          ) : (
                            <button
                              aria-label={`Remove ${v.title}`}
                              title="Remove video"
                              onClick={() => setConfirmDeleteVideoId(v.video_id)}
                              className="hidden group-hover:flex items-center justify-center w-6 h-6 rounded text-[var(--fg-muted)] hover:text-[var(--danger)] shrink-0 cursor-pointer"
                            >
                              <Trash2 size={12} />
                            </button>
                          )}
                        </div>
                      );
                    })
                  )}
                </div>
              </aside>
            )}
          </div>
        )}

        {tab === "skill" && (
          <div className="flex-1 overflow-y-auto px-10 py-8">
            <div className="max-w-[680px] mx-auto">
              <header className="mb-7">
                <h1 className="text-[22px] font-semibold tracking-[-0.025em] text-[var(--fg-primary)]">
                  Export Skill
                </h1>
                <p className="mt-1 text-[13px] text-[var(--fg-secondary)]">
                  Turn <span className="text-[var(--fg-primary)]">{activeCollection?.name}</span> into a
                  reusable instruction guide. Review before saving.
                </p>
              </header>

              <form onSubmit={handleGenerateSkill} className="space-y-4 mb-8">
                <div>
                  <label className="block text-[12px] text-[var(--fg-secondary)] mb-1.5">
                    Skill name
                  </label>
                  <input
                    value={skillName}
                    onChange={(e) => setSkillName(e.target.value)}
                    placeholder="e.g. product-strategy-notes"
                    className="w-full h-10 px-3.5 rounded-xl bg-[var(--bg-input)] text-[13.5px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                  />
                  <p className="mt-1.5 text-[11.5px] text-[var(--fg-muted)]">
                    Saves to ~/.agents/skills/{skillSlug || "<skill-name>"}/SKILL.md
                  </p>
                </div>
                <div>
                  <label className="block text-[12px] text-[var(--fg-secondary)] mb-1.5">
                    Short description (optional)
                  </label>
                  <input
                    value={skillDesc}
                    onChange={(e) => setSkillDesc(e.target.value)}
                    placeholder="When should an assistant use this skill?"
                    className="w-full h-10 px-3.5 rounded-xl bg-[var(--bg-input)] text-[13.5px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                  />
                </div>
                {boot.videos.length > 0 && (
                  <div className="rounded-xl bg-[var(--bg-surface)] ring-1 ring-[var(--border-subtle)] p-3">
                    <div className="flex items-center justify-between mb-2">
                      <span className="text-[12px] font-medium text-[var(--fg-secondary)] tabular-nums">
                        Videos included (
                        {boot.videos.filter((v) => !excludedSourceIds.has(v.video_id)).length}/
                        {boot.videos.length})
                      </span>
                      {boot.videos.length > 1 && (
                        <button
                          type="button"
                          onClick={() => {
                            if (excludedSourceIds.size === 0) {
                              setExcludedSourceIds(new Set(boot.videos.map((v) => v.video_id)));
                            } else {
                              setExcludedSourceIds(new Set());
                            }
                          }}
                          className="text-[11.5px] text-[var(--accent-text)] hover:underline cursor-pointer"
                        >
                          {excludedSourceIds.size === 0 ? "None" : "All"}
                        </button>
                      )}
                    </div>
                    <div className="max-h-40 overflow-y-auto space-y-1">
                      {boot.videos.map((v) => {
                        const included = !excludedSourceIds.has(v.video_id);
                        return (
                          <button
                            key={v.video_id}
                            type="button"
                            onClick={() =>
                              setExcludedSourceIds((prev) => {
                                const next = new Set(prev);
                                if (next.has(v.video_id)) next.delete(v.video_id);
                                else next.add(v.video_id);
                                return next;
                              })
                            }
                            className="w-full px-2 py-1.5 rounded-lg hover:bg-[var(--bg-subtle)] flex items-center gap-2 text-left cursor-pointer"
                          >
                            <span
                              className={`w-4 h-4 rounded flex items-center justify-center shrink-0 ${
                                included
                                  ? "bg-[var(--accent)] text-white"
                                  : "ring-1 ring-[var(--border-strong)] text-transparent"
                              }`}
                            >
                              <Check size={10} strokeWidth={3} />
                            </span>
                            <span className="text-[12.5px] text-[var(--fg-primary)] truncate flex-1">
                              {v.title}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </div>
                )}
                <div className="flex items-center justify-between pt-1">
                  <span className="text-[12.5px] text-[var(--fg-muted)] flex items-center gap-2">
                    {!hasAiReady ? (
                      <>
                        <span>AI not configured</span>
                        <button
                          type="button"
                          onClick={() => setTab("settings")}
                          className="text-[var(--accent-text)] hover:text-[var(--accent-text-hover)] underline underline-offset-2 cursor-pointer"
                        >
                          Set up AI
                        </button>
                      </>
                    ) : boot.videos.length === 0 ? (
                      "Add videos in Discover first"
                    ) : (
                      <>
                        Using {boot.videos.filter((v) => !excludedSourceIds.has(v.video_id)).length}{" "}
                        {boot.videos.filter((v) => !excludedSourceIds.has(v.video_id)).length === 1
                          ? "video"
                          : "videos"}
                      </>
                    )}
                  </span>
                  <button
                    type="submit"
                    disabled={
                      generatingSkill ||
                      !skillName.trim() ||
                      boot.videos.filter((v) => !excludedSourceIds.has(v.video_id)).length === 0 ||
                      !hasAiReady
                    }
                    className="h-9 px-4 rounded-lg bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] text-[13px] font-medium hover:bg-[var(--bg-primary-hover)] disabled:opacity-40 flex items-center gap-2 cursor-pointer"
                  >
                    {generatingSkill && <Loader2 size={14} className="animate-spin" />}
                    {generatingSkill ? "Generating…" : "Generate preview"}
                  </button>
                </div>
              </form>

              {skillPreview && (
                <div className="space-y-3">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-1 bg-[var(--bg-subtle)] p-0.5 rounded-lg">
                      <button
                        type="button"
                        onClick={() => setSkillViewMode("preview")}
                        className={`h-7 px-2.5 rounded-md text-[12px] cursor-pointer ${
                          skillViewMode === "preview"
                            ? "bg-[var(--bg-active)] text-[var(--fg-primary)] font-medium"
                            : "text-[var(--fg-secondary)] hover:text-[var(--fg-primary)]"
                        }`}
                      >
                        Preview
                      </button>
                      <button
                        type="button"
                        onClick={() => setSkillViewMode("edit")}
                        className={`h-7 px-2.5 rounded-md text-[12px] cursor-pointer ${
                          skillViewMode === "edit"
                            ? "bg-[var(--bg-active)] text-[var(--fg-primary)] font-medium"
                            : "text-[var(--fg-secondary)] hover:text-[var(--fg-primary)]"
                        }`}
                      >
                        Edit
                      </button>
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() => void handleCopyText(skillPreview, "Skill copied")}
                        className="h-8 px-2.5 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12px] text-[var(--fg-primary)] flex items-center gap-1.5 cursor-pointer"
                      >
                        <Copy size={12} /> Copy
                      </button>
                      <button
                        onClick={() => void handleSaveSkill()}
                        disabled={savingSkill}
                        className="h-8 px-3.5 rounded-lg bg-[var(--accent)] text-white text-[12.5px] font-medium hover:bg-[#2563eb] disabled:opacity-60 cursor-pointer"
                      >
                        {savingSkill ? "Saving…" : "Save skill"}
                      </button>
                    </div>
                  </div>

                  {skillViewMode === "preview" ? (
                    <div className="p-5 rounded-xl bg-[var(--bg-surface)] ring-1 ring-[var(--border-default)]">
                      <MarkdownAnswer
                        content={skillPreview}
                        videoTitles={videoTitles}
                        onOpenTimestamp={openTimestamp}
                        onOpenExternal={(url) => void openExternal(url)}
                      />
                    </div>
                  ) : (
                    <textarea
                      value={skillPreview}
                      onChange={(e) => setSkillPreview(e.target.value)}
                      rows={16}
                      className="w-full p-4 rounded-xl bg-[var(--bg-surface)] text-[13px] leading-relaxed text-[var(--fg-primary)] font-mono ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)] resize-y"
                    />
                  )}

                  {skillSavedPath && (
                    <div className="flex items-center justify-between gap-3 pt-1">
                      <span className="text-[12.5px] text-[var(--success)] truncate">
                        Saved to {skillSavedPath}
                      </span>
                      <button
                        type="button"
                        onClick={() => void handleRevealSkillDir()}
                        className="h-7 px-2.5 rounded-md bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12px] text-[var(--fg-primary)] flex items-center gap-1.5 shrink-0 cursor-pointer"
                      >
                        <FolderOpen size={12} /> Reveal folder
                      </button>
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>
        )}

        {tab === "settings" && (
          <SettingsView
            data={boot}
            themePref={themePref}
            onThemeChange={handleThemeChange}
            onRefresh={() => refresh()}
            onToast={showToast}
          />
        )}

        {/* Transcript Viewer Drawer */}
        {viewingVideo && (
          <div className="fixed inset-0 z-40 flex justify-end">
            <div
              className="flex-1 bg-[var(--overlay)]"
              onClick={() => {
                setViewingVideo(null);
                setTranscriptQuery("");
              }}
            />
            <div className="w-[460px] max-w-[90vw] bg-[var(--bg-sidebar)] border-l border-[var(--border-default)] flex flex-col shadow-2xl">
              <div className="px-5 py-4 border-b border-[var(--border-subtle)] space-y-3">
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <h3 className="text-[14px] font-semibold text-[var(--fg-primary)] leading-snug line-clamp-2">
                      {viewingVideo.title}
                    </h3>
                    <div className="mt-1 flex items-center gap-3">
                      <button
                        onClick={() => void openExternal(viewingVideo.url)}
                        className="flex items-center gap-1 text-[12px] text-[var(--accent-text)] hover:text-[var(--accent-text-hover)] cursor-pointer"
                      >
                        Open on YouTube <ExternalLink size={11} />
                      </button>
                      {transcriptLines.length > 0 && (
                        <button
                          onClick={() =>
                            void handleCopyText(
                              transcriptLines
                                .map((l) => `[${formatDuration(l.start_secs)}] ${l.text}`)
                                .join("\n"),
                              "Transcript copied",
                            )
                          }
                          className="flex items-center gap-1 text-[12px] text-[var(--fg-secondary)] hover:text-[var(--fg-primary)] cursor-pointer"
                        >
                          <Copy size={11} /> Copy
                        </button>
                      )}
                    </div>
                  </div>
                  <button
                    aria-label="Close transcript"
                    onClick={() => {
                      setViewingVideo(null);
                      setTranscriptQuery("");
                    }}
                    className="w-7 h-7 flex items-center justify-center rounded-md text-[var(--fg-muted)] hover:text-[var(--fg-primary)] hover:bg-[var(--bg-subtle)] cursor-pointer shrink-0"
                  >
                    <X size={15} />
                  </button>
                </div>
                {transcriptLines.length > 0 && (
                  <div className="relative">
                    <Search
                      size={13}
                      className="absolute left-3 top-1/2 -translate-y-1/2 text-[var(--fg-muted)]"
                    />
                    <input
                      type="text"
                      value={transcriptQuery}
                      onChange={(e) => setTranscriptQuery(e.target.value)}
                      placeholder="Search transcript…"
                      className="w-full h-8 pl-8 pr-7 rounded-lg bg-[var(--bg-canvas)] text-[12.5px] text-[var(--fg-primary)] placeholder-[var(--fg-faint)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                    />
                    {transcriptQuery && (
                      <button
                        type="button"
                        aria-label="Clear transcript search"
                        onClick={() => setTranscriptQuery("")}
                        className="absolute right-2 top-1/2 -translate-y-1/2 text-[var(--fg-muted)] hover:text-[var(--fg-primary)] cursor-pointer"
                      >
                        <X size={12} />
                      </button>
                    )}
                  </div>
                )}
              </div>
              <div className="flex-1 overflow-y-auto px-5 py-4 space-y-2.5">
                {loadingTranscript ? (
                  <div className="py-12 flex justify-center text-[var(--fg-muted)]">
                    <Loader2 size={18} className="animate-spin" />
                  </div>
                ) : transcriptLines.length === 0 ? (
                  <p className="text-[13px] text-[var(--fg-muted)]">No transcript segments stored.</p>
                ) : (
                  (() => {
                    const q = transcriptQuery.trim().toLowerCase();
                    const filtered = q
                      ? transcriptLines.filter((l) => l.text.toLowerCase().includes(q))
                      : transcriptLines;
                    if (filtered.length === 0) {
                      return (
                        <p className="text-[13px] text-[var(--fg-muted)]">
                          No matches for "{transcriptQuery}".
                        </p>
                      );
                    }
                    return filtered.map((line, i) => (
                      <div key={i} className="flex items-start gap-3 text-[13px]">
                        <button
                          onClick={() => openTimestamp(viewingVideo.video_id, line.start_secs)}
                          className="w-12 text-right text-[11.5px] text-[var(--accent-text)] hover:text-[var(--accent-text-hover)] tabular-nums shrink-0 pt-0.5 cursor-pointer"
                        >
                          {formatDuration(line.start_secs)}
                        </button>
                        <span className="text-[var(--fg-body)] leading-relaxed select-text min-w-0">
                          {line.text}
                        </span>
                      </div>
                    ));
                  })()
                )}
              </div>
              <div className="px-5 py-3 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)] space-y-2 shrink-0">
                <input
                  type="text"
                  value={videoTagsInput}
                  onChange={(e) => setVideoTagsInput(e.target.value)}
                  placeholder="Tags (comma-separated, e.g. architecture, async)"
                  className="w-full h-8 px-2.5 rounded-lg bg-[var(--bg-input)] text-[12px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)]"
                />
                <div className="flex items-end gap-2">
                  <textarea
                    rows={2}
                    value={videoNote}
                    onChange={(e) => setVideoNote(e.target.value)}
                    placeholder="Personal notes about this video…"
                    className="flex-1 px-2.5 py-1.5 rounded-lg bg-[var(--bg-input)] text-[12px] text-[var(--fg-primary)] placeholder-[var(--fg-muted)] ring-1 ring-[var(--border-default)] focus:outline-none focus:ring-[var(--accent)] resize-none"
                  />
                  <button
                    type="button"
                    disabled={savingMeta}
                    onClick={() => void handleSaveVideoMeta()}
                    className="h-8 px-3 rounded-lg bg-[var(--bg-primary)] text-[var(--fg-primary-btn)] text-[12px] font-medium hover:bg-[var(--bg-primary-hover)] disabled:opacity-50 shrink-0 cursor-pointer"
                  >
                    {savingMeta ? "Saving…" : "Save"}
                  </button>
                </div>
              </div>
            </div>
          </div>
        )}

        {/* Quiet toast */}
        {toast && (
          <div
            className={`fixed bottom-5 right-5 px-3.5 py-2 rounded-lg text-[12.5px] font-medium shadow-2xl flex items-center gap-2.5 z-50 ring-1 ${
              toast.isError
                ? "bg-[var(--danger-bg)] text-[var(--danger)] ring-[var(--danger-ring)]"
                : "bg-[var(--bg-surface-hover)] text-[var(--fg-primary)] ring-[var(--border-strong)]"
            }`}
          >
            <span>{toast.msg}</span>
            <button
              aria-label="Dismiss notification"
              onClick={() => setToast(null)}
              className="text-current opacity-60 hover:opacity-100 cursor-pointer"
            >
              <X size={13} />
            </button>
          </div>
        )}
      </main>
    </div>
  );
}
