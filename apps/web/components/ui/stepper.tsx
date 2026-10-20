"use client";

import { Check } from "lucide-react";
import { cn } from "@/lib/utils";

/**
 * Shared wizard progress rail: numbered circles that turn into check marks
 * once visited, joined by connector lines. Completed steps are clickable to
 * jump back; future steps are disabled because later steps may depend on
 * earlier input.
 */
export function Stepper({
  steps,
  current,
  onSelect,
  label = "Progress",
}: {
  steps: readonly string[];
  current: number;
  onSelect?: (step: number) => void;
  label?: string;
}) {
  return (
    <nav aria-label={label}>
      <div className="flex items-center gap-1 border-b border-line px-6 py-4">
        {steps.map((caption, i) => (
          <div key={caption} className="flex min-w-0 flex-1 items-center gap-1">
            <button
              type="button"
              onClick={() => i < current && onSelect?.(i)}
              disabled={i >= current}
              className={cn(
                "tnum flex items-center gap-2 rounded-md px-1.5 py-1 text-xs font-medium transition",
                "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent",
                i < current && "cursor-pointer text-muted hover:text-fg",
                i === current && "text-fg",
                i > current && "text-subtle",
              )}
              aria-current={i === current ? "step" : undefined}
            >
              <span
                className={cn(
                  "flex size-5 shrink-0 items-center justify-center rounded-full border text-[10px]",
                  i < current && "border-accent/40 bg-accent-soft text-accent",
                  i === current && "border-accent bg-accent-soft text-accent",
                  i > current && "border-line text-subtle",
                )}
              >
                {i < current ? <Check className="size-3" /> : i + 1}
              </span>
              <span className="hidden truncate sm:inline">{caption}</span>
            </button>
            {i < steps.length - 1 ? (
              <span
                aria-hidden
                className={cn(
                  "h-px flex-1",
                  i < current ? "bg-accent/40" : "bg-line",
                )}
              />
            ) : null}
          </div>
        ))}
      </div>
    </nav>
  );
}
