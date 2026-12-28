import { Badge, type Tone } from "designos";
import type { Connection } from "@/lib/api/types";

export type ConnectionState = "active" | "attention" | "disabled";

type Look = { state: ConnectionState; tone: Tone; label: string };

function look(conn: Connection): Look {
  if (!conn.enabled || conn.status === "disabled") return { state: "disabled", tone: "neutral", label: "Disabled" };
  if (needsProviderSignIn(conn)) return { state: "attention", tone: "warn", label: "Sign-in needed" };
  if (conn.last_test_ok === false) return { state: "attention", tone: "warn", label: "Last test failed" };
  return { state: "active", tone: "ok", label: "Active" };
}

/** Created for provider sign-in, but nobody approved it yet, so it serves no tools. */
export function needsProviderSignIn(conn: Connection): boolean {
  return conn.auth_type === "oauth" && !conn.has_credential;
}

export function connectionState(conn: Connection): ConnectionState {
  return look(conn).state;
}

export function ConnectionStatus({ connection }: { connection: Connection }) {
  const { tone, label } = look(connection);
  return <Badge tone={tone}>{label}</Badge>;
}
