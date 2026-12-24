import React, { useState } from "react";
import { Check, Copy, Play } from "lucide-react";

interface MarkdownAnswerProps {
  content: string;
  videoTitles?: Record<string, string>;
  onOpenTimestamp?: (videoId: string, seconds: number) => void;
  onOpenExternal?: (url: string) => void;
}

function parseTimestampToSeconds(ts: string): number {
  const parts = ts.split(":").map((n) => parseInt(n, 10));
  if (parts.some((n) => Number.isNaN(n))) return 0;
  if (parts.length === 3) return parts[0] * 3600 + parts[1] * 60 + parts[2];
  if (parts.length === 2) return parts[0] * 60 + parts[1];
  return 0;
}

function CodeBlock({ code, lang }: { code: string; lang?: string }) {
  const [copied, setCopied] = useState(false);

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(code);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      /* ignore */
    }
  }

  return (
    <div className="my-3 rounded-xl bg-[var(--bg-surface)] ring-1 ring-[var(--border-subtle)] overflow-hidden group">
      <div className="flex items-center justify-between px-3.5 py-1.5 border-b border-[var(--border-subtle)] text-[11px] text-[var(--fg-muted)]">
        <span>{lang || "code"}</span>
        <button
          type="button"
          onClick={() => void handleCopy()}
          aria-label="Copy code"
          className="flex items-center gap-1 hover:text-[var(--fg-primary)] transition-colors cursor-pointer"
        >
          {copied ? <Check size={11} className="text-[var(--success)]" /> : <Copy size={11} />}
          <span>{copied ? "Copied" : "Copy"}</span>
        </button>
      </div>
      <pre className="p-3.5 overflow-x-auto text-[12.5px] leading-relaxed text-[var(--fg-primary)] font-mono select-text">
        <code>{code}</code>
      </pre>
    </div>
  );
}

function renderInline(
  text: string,
  videoTitles: Record<string, string>,
  onOpenTimestamp?: (videoId: string, seconds: number) => void,
  onOpenExternal?: (url: string) => void,
  keyPrefix = "in",
  depth = 0,
): React.ReactNode[] {
  if (depth > 3) return [text];

  const pattern =
    /(\[[A-Za-z0-9_-]{6,15}\s*@\s*\d{1,2}:\d{2}(?::\d{2})?\]|\[[^\]]+\]\(https?:\/\/[^\s)]+\)|`[^`]+`|\*\*[^*]+\*\*|\*[^*\n]+\*)/g;
  const parts = text.split(pattern);
  return parts.map((part, idx) => {
    const key = `${keyPrefix}-${idx}`;
    const cite = part.match(/^\[([A-Za-z0-9_-]{6,15})\s*@\s*(\d{1,2}:\d{2}(?::\d{2})?)\]$/);
    if (cite) {
      const vid = cite[1];
      const ts = cite[2];
      const secs = parseTimestampToSeconds(ts);
      const title = videoTitles[vid] ?? "Open video at timestamp";
      return (
        <button
          key={key}
          type="button"
          title={`${title} (${ts})`}
          onClick={() => onOpenTimestamp?.(vid, secs)}
          className="inline-flex items-center gap-1 mx-0.5 px-1.5 py-0.5 rounded-md bg-[var(--accent)]/12 hover:bg-[var(--accent)]/22 text-[var(--accent-text-hover)] text-[12px] font-medium tabular-nums align-baseline transition-colors cursor-pointer"
        >
          <Play size={9} fill="currentColor" strokeWidth={0} />
          {ts}
        </button>
      );
    }
    const mdLink = part.match(/^\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)$/);
    if (mdLink) {
      const label = mdLink[1];
      const url = mdLink[2];
      return (
        <button
          key={key}
          type="button"
          title={url}
          onClick={() => onOpenExternal?.(url)}
          className="text-[var(--accent-text)] hover:text-[var(--accent-text-hover)] underline decoration-[#60a5fa]/40 underline-offset-2 cursor-pointer"
        >
          {label}
        </button>
      );
    }
    if (part.startsWith("`") && part.endsWith("`") && part.length >= 2) {
      return (
        <code
          key={key}
          className="px-1.5 py-0.5 rounded bg-[var(--bg-subtle)] text-[var(--fg-primary)] text-[12.5px] font-mono"
        >
          {part.slice(1, -1)}
        </code>
      );
    }
    if (part.startsWith("**") && part.endsWith("**") && part.length >= 4) {
      return (
        <strong key={key} className="font-semibold text-[var(--fg-primary)]">
          {renderInline(
            part.slice(2, -2),
            videoTitles,
            onOpenTimestamp,
            onOpenExternal,
            key,
            depth + 1,
          )}
        </strong>
      );
    }
    if (part.startsWith("*") && part.endsWith("*") && part.length >= 2) {
      return (
        <em key={key} className="italic text-[var(--fg-primary)]">
          {renderInline(
            part.slice(1, -1),
            videoTitles,
            onOpenTimestamp,
            onOpenExternal,
            key,
            depth + 1,
          )}
        </em>
      );
    }
    return <React.Fragment key={key}>{part}</React.Fragment>;
  });
}

export function MarkdownAnswer({
  content,
  videoTitles = {},
  onOpenTimestamp,
  onOpenExternal,
}: MarkdownAnswerProps) {
  const lines = content.replace(/\r\n/g, "\n").split("\n");
  const blocks: React.ReactNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];

    // Fenced code block
    if (line.trim().startsWith("```")) {
      const lang = line.trim().slice(3).trim();
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i++;
      }
      i++;
      blocks.push(<CodeBlock key={`code-${i}`} code={codeLines.join("\n")} lang={lang} />);
      continue;
    }

    if (!line.trim()) {
      i++;
      continue;
    }

    const heading = line.match(/^(#{1,3})\s+(.+)$/);
    if (heading) {
      const level = heading[1].length;
      const cls =
        level === 1
          ? "text-[17px] font-semibold text-[var(--fg-primary)] mt-5 mb-2 tracking-[-0.01em]"
          : level === 2
            ? "text-[15.5px] font-semibold text-[var(--fg-primary)] mt-4 mb-1.5"
            : "text-[14px] font-semibold text-[var(--fg-primary)] mt-3.5 mb-1";
      blocks.push(
        <div key={`h-${i}`} className={cls}>
          {renderInline(heading[2], videoTitles, onOpenTimestamp, onOpenExternal, `h-${i}`)}
        </div>,
      );
      i++;
      continue;
    }

    if (/^\s*[-*•]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*•]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*[-*•]\s+/, ""));
        i++;
      }
      blocks.push(
        <ul key={`ul-${i}`} className="my-2.5 pl-5 space-y-1.5 list-disc marker:text-[var(--fg-faint)]">
          {items.map((item, idx) => (
            <li key={idx} className="leading-[1.65]">
              {renderInline(item, videoTitles, onOpenTimestamp, onOpenExternal, `li-${i}-${idx}`)}
            </li>
          ))}
        </ul>,
      );
      continue;
    }

    if (/^\s*\d+[.)]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*\d+[.)]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*\d+[.)]\s+/, ""));
        i++;
      }
      blocks.push(
        <ol
          key={`ol-${i}`}
          className="my-2.5 pl-5 space-y-1.5 list-decimal marker:text-[var(--fg-muted)]"
        >
          {items.map((item, idx) => (
            <li key={idx} className="leading-[1.65]">
              {renderInline(item, videoTitles, onOpenTimestamp, onOpenExternal, `oli-${i}-${idx}`)}
            </li>
          ))}
        </ol>,
      );
      continue;
    }

    if (line.trim().startsWith("> ")) {
      const qLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith("> ")) {
        qLines.push(lines[i].trim().slice(2));
        i++;
      }
      blocks.push(
        <blockquote
          key={`bq-${i}`}
          className="my-3 pl-3.5 border-l-2 border-[var(--border-strong)] text-[var(--fg-secondary)] leading-[1.65]"
        >
          {renderInline(qLines.join(" "), videoTitles, onOpenTimestamp, onOpenExternal, `bq-${i}`)}
        </blockquote>,
      );
      continue;
    }

    const pLines: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !lines[i].trim().startsWith("```") &&
      !/^(#{1,3})\s+/.test(lines[i]) &&
      !/^\s*[-*•]\s+/.test(lines[i]) &&
      !/^\s*\d+[.)]\s+/.test(lines[i]) &&
      !lines[i].trim().startsWith("> ")
    ) {
      pLines.push(lines[i]);
      i++;
    }
    blocks.push(
      <p key={`p-${i}`} className="leading-[1.7] text-[var(--fg-primary)]">
        {renderInline(pLines.join(" "), videoTitles, onOpenTimestamp, onOpenExternal, `p-${i}`)}
      </p>,
    );
  }

  return <div className="space-y-3 text-[14.5px] select-text">{blocks}</div>;
}
