import type { AuditEvent } from "@/lib/api/types";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

export type ActivityHistory = {
  /** "14 days", "24 hours" or "hour". */
  period: string;
  /** What one point covers: "day", "hour" or "5 minutes". */
  per: string;
  total: number;
  points: { label: string; detail: string; value: number }[];
  /** The events that were counted. */
  events: AuditEvent[];
};

type Period = { period: string; per: string; starts: (now: number) => number[]; label: Format; detail: Format };
type Format = (start: Date) => string;

const time: Format = (d) => d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });

/** The starts of `count` equal steps, the last one holding `now`. */
const steps = (count: number, size: number) => (now: number) => {
  const last = Math.floor(now / size) * size;
  return Array.from({ length: count }, (_, i) => last - (count - 1 - i) * size);
};

const PERIODS: Period[] = [
  {
    period: "14 days",
    per: "day",
    // Calendar days in the reader's time zone, which are not always 24 hours long.
    starts: (now) => {
      const today = new Date(now);
      return Array.from({ length: 14 }, (_, i) =>
        new Date(today.getFullYear(), today.getMonth(), today.getDate() - 13 + i).getTime(),
      );
    },
    label: (d) => d.toLocaleDateString(undefined, { day: "numeric", month: "short" }),
    detail: (d) => d.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "short" }),
  },
  { period: "24 hours", per: "hour", starts: steps(24, HOUR), label: time, detail: (d) => `From ${time(d)}` },
  { period: "hour", per: "5 minutes", starts: steps(12, 5 * MINUTE), label: time, detail: (d) => `From ${time(d)}` },
];

/**
 * Events counted over the longest period that `events` covers completely.
 * `events` is the newest page of the log; `hasOlder` says whether more exist.
 * Null when even the last hour holds more than one page. `counts` picks the
 * events to count; the others still show how far back the page reaches.
 */
export function activityHistory(
  events: AuditEvent[],
  hasOlder: boolean,
  now: number,
  counts: (event: AuditEvent) => boolean = () => true,
): ActivityHistory | null {
  const timeOf = (event: AuditEvent) => new Date(event.created_at).getTime();
  const covered = hasOlder ? Math.min(...events.map(timeOf)) : -Infinity;

  for (const { period, per, starts, label, detail } of PERIODS) {
    const from = starts(now);
    if (covered > from[0]) continue;
    const counted = events.filter((event) => counts(event) && timeOf(event) >= from[0]);
    const values = from.map(() => 0);
    for (const event of counted) values[from.findLastIndex((start) => timeOf(event) >= start)] += 1;
    return {
      period,
      per,
      total: counted.length,
      events: counted,
      points: from.map((start, i) => {
        const d = new Date(start);
        return { label: label(d), detail: detail(d) + (i === from.length - 1 ? ", so far" : ""), value: values[i] };
      }),
    };
  }
  return null;
}
