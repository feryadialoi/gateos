/** Small deterministic display formatters. No external date lib to keep the bundle lean. */

export function relativeTime(iso: string | null | undefined): string {
  if (!iso) return "never";
  const then = new Date(iso).getTime();
  if (Number.isNaN(then)) return "unknown";
  const diff = Date.now() - then;
  const abs = Math.abs(diff);
  const future = diff < 0;
  const minutes = Math.round(abs / 60_000);
  let label: string;
  if (minutes < 1) label = "just now";
  else if (minutes < 60) label = `${minutes}m`;
  else if (minutes < 60 * 24) {
    const h = Math.round(minutes / 60);
    label = `${h}h`;
  } else if (minutes < 60 * 24 * 30) {
    const d = Math.round(minutes / (60 * 24));
    label = `${d}d`;
  } else {
    label = new Date(iso).toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
      year: new Date(iso).getFullYear() === new Date().getFullYear() ? undefined : "numeric",
    });
  }
  if (label === "just now") return label;
  return future ? `in ${label}` : `${label} ago`;
}

export function formatDateTime(iso: string | null | undefined): string {
  if (!iso) return "never";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "unknown";
  return d.toLocaleString(undefined, {
    dateStyle: "medium",
    timeStyle: "short",
  });
}

/** Up to two letters for an avatar. Empty when there is no name. */
export function initials(name: string | null | undefined): string {
  const words = (name ?? "").split(/\s+/).filter(Boolean);
  return words.slice(0, 2).map((word) => [...word][0]).join("").toUpperCase();
}

export function errorMessage(error: unknown): string {
  // What fetch throws without an answer, as Chrome, Safari and Firefox word it.
  if (error instanceof TypeError && /failed to fetch|load failed|networkerror/i.test(error.message)) {
    return "GateOS did not answer. Check your internet connection.";
  }
  if (error instanceof Error) return error.message || "Something went wrong";
  return "Something went wrong";
}
