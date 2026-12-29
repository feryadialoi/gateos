/**
 * Model types re-exported from the generated OpenAPI schema.
 * Definitions live in docs/contracts/openapi.yaml — never invent fields.
 */
export type { components, operations, paths } from "@/lib/api/openapi";

import type { components } from "@/lib/api/openapi";

export type User = components["schemas"]["User"];
export type Me = components["schemas"]["Me"];
export type Connection = components["schemas"]["Connection"];
export type ConnectionInput = components["schemas"]["ConnectionInput"];
export type ConnectionAuthType = Connection["auth_type"];
export type TestResult = components["schemas"]["TestResult"];
export type CapabilitySnapshot = components["schemas"]["CapabilitySnapshot"];
export type NamespacedTool = components["schemas"]["NamespacedTool"];
export type GatewayCredential = components["schemas"]["GatewayCredential"];
export type GatewayCredentialCreated = components["schemas"]["GatewayCredentialCreated"];
export type AuditEvent = components["schemas"]["AuditEvent"];
export type GatewaySettings = components["schemas"]["GatewaySettings"];
export type ToolExposure = GatewaySettings["tool_exposure"];
export type ApiErrorCode =
  components["schemas"]["Error"]["error"]["code"];

/** SSO-granted MCP client (connected app) visible in the gateway page. */
export type ConnectedAppInfo = {
  id: string;
  client_name: string;
  scopes: string;
  created_at: string;
  expires_at: string;
  last_used_at: string | null;
  revoked_at: string | null;
};

/** Consent-screen data for a pending MCP client authorization. */
export type ConnectedAppConsent = {
  flow_id: string;
  client_name: string;
  scopes: string;
  redirect_uri: string;
};
