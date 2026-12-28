"use client";

import { useCallback, useMemo } from "react";
import type { AuditEvent } from "@/lib/api/types";
import { useConnections, useGatewayCredentials } from "@/lib/queries";

const LABELS: Record<string, string> = {
  "client_app.authorized": "App connected",
  "client_app.registered": "App registered",
  "client_app.revoked": "App revoked",
  "connection.authorized": "Connection authorized",
  "connection.oauth_refreshed": "Provider sign-in renewed",
  "connection.refreshed": "Tools refreshed",
  "gateway.tool_executed": "Tool called",
  "gateway_credential.created": "Credential created",
  "gateway_credential.revoked": "Credential revoked",
  "gateway_settings.updated": "Gateway settings changed",
  "user.signed_in": "Signed in",
  "user.signed_out": "Signed out",
};

/** Words for an audit action. Unknown actions are spelled out: `a.b_c` reads "A b c". */
export function activityLabel(action: string): string {
  const known = LABELS[action];
  if (known) return known;
  const words = action.replace(/[._]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

type Detail = Record<string, unknown>;

function recordedSubject(event: AuditEvent): string | null {
  const detail = (event.detail ?? {}) as Detail;
  for (const key of ["gateway_tool_name", "public_name", "tool", "connection_name", "display_name", "client_name", "name"]) {
    const value = detail[key];
    if (typeof value === "string" && value) return value;
  }
  return null;
}

/**
 * What an event was about: a tool, a connection or a credential. Many events
 * hold only an id, so the name is looked up; a deleted one has no name left.
 */
export function useActivitySubject(): (event: AuditEvent) => string | null {
  const connections = useConnections().data;
  const credentials = useGatewayCredentials().data;
  const names = useMemo(
    () =>
      new Map([
        ...(connections ?? []).map((conn) => [conn.id, conn.display_name] as const),
        ...(credentials ?? []).map((cred) => [cred.id, cred.name] as const),
      ]),
    [connections, credentials],
  );
  return useCallback(
    (event) => recordedSubject(event) ?? (event.resource_id ? (names.get(event.resource_id) ?? null) : null),
    [names],
  );
}

export function activityFailed(event: AuditEvent): boolean {
  return ((event.detail ?? {}) as Detail).ok === false;
}
