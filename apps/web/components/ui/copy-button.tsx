"use client";

import * as React from "react";
import { Check } from "lucide-react";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

type CopyButtonProps = {
  value: string;
  label?: string;
  className?: string;
  /** Visual style — a small icon button by default, or text button. */
  look?: "icon" | "text";
};

export function CopyButton({
  value,
  label = "Copy",
  className,
  look = "icon",
}: CopyButtonProps) {
  const [copied, setCopied] = React.useState(false);

  async function copy() {
    try {
      await navigator.clipboard.writeText(value);
    } catch {
      // Clipboard API can be denied; still show feedback so users can retry manually.
    } finally {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1400);
    }
  }

  if (look === "text") {
    return (
      <button
        type="button"
        onClick={copy}
        className={cn(
          "inline-flex h-6 items-center gap-1 rounded px-1 text-xs text-muted transition hover:text-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent",
          className,
        )}
        aria-label={`${label}: ${value}`}
      >
        {copied ? <Check className="size-3.5 text-success" /> : null}
        {copied ? "Copied" : label}
      </button>
    );
  }

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          onClick={copy}
          className={cn(
            "inline-flex size-6 items-center justify-center rounded text-subtle transition hover:bg-raised hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent",
            className,
          )}
          aria-label={`${label}: ${value}`}
        >
          <CopyIcon copied={copied} />
        </button>
      </TooltipTrigger>
      <TooltipContent>{copied ? "Copied" : label}</TooltipContent>
    </Tooltip>
  );
}

function CopyIcon({ copied }: { copied: boolean }) {
  if (copied) return <Check className="size-3.5 text-success" aria-hidden />;
  return (
    <svg
      width="14"
      height="14"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      <rect width="14" height="14" x="8" y="8" rx="2" ry="2" />
      <path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" />
    </svg>
  );
}

/** Monospace value chip with inline copy, used for URLs, token prefixes, gateway tool names. */
export function CopyValue({
  value,
  display,
  label = "Copy value",
  className,
}: {
  value: string;
  display?: string;
  label?: string;
  className?: string;
}) {
  return (
    <span
      className={cn(
        "tnum inline-flex max-w-full items-center gap-1 rounded-md border border-line bg-raised px-2 py-0.5 font-mono text-xs text-fg",
        className,
      )}
    >
      <span className="truncate" title={display ?? value}>
        {display ?? value}
      </span>
      <CopyButton value={value} label={label} className="-mr-0.5 shrink-0" />
    </span>
  );
}
