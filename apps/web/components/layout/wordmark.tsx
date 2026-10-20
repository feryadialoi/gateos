import { cn } from "@/lib/utils";

export function Wordmark({
  className,
  size = "md",
}: {
  className?: string;
  size?: "sm" | "md";
}) {
  return (
    <span
      className={cn(
        "inline-flex items-center gap-2 font-semibold tracking-tight",
        size === "sm" ? "text-[13px]" : "text-[15px]",
        className,
      )}
    >
      <GateMark className={size === "sm" ? "size-4" : "size-5"} />
      Stein-Gate
    </span>
  );
}

/** The gate glyph: two pillars and a lintel. */
export function GateMark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 20 20" fill="none" className={className} aria-hidden>
      <path
        d="M3.5 17.5V9C3.5 5.4 6.4 2.5 10 2.5C13.6 2.5 16.5 5.4 16.5 9V17.5"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
      />
      <path d="M2 17.5H18" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
      <circle cx="10" cy="9" r="1.75" fill="var(--accent)" />
    </svg>
  );
}
