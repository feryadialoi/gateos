/**
 * Model types re-exported from the generated OpenAPI schema.
 * Definitions live in docs/contracts/openapi.yaml — never invent fields.
 */
export type { components, operations, paths } from "@/lib/api/openapi";

import type { components } from "@/lib/api/openapi";

export type User = components["schemas"]["User"];
export type Connection = components["schemas"]["Connection"];
export type ConnectionInput = components["schemas"]["ConnectionInput"];
export type ConnectionAuthType = Connection["auth_type"];
export type TestResult = components["schemas"]["TestResult"];
export type CapabilitySnapshot = components["schemas"]["CapabilitySnapshot"];
export type NamespacedTool = components["schemas"]["NamespacedTool"];
export type GatewayCredential = components["schemas"]["GatewayCredential"];
export type GatewayCredentialCreated = components["schemas"]["GatewayCredentialCreated"];
export type VirtualServer = components["schemas"]["VirtualServer"];
export type VirtualServerInput = components["schemas"]["VirtualServerInput"];
export type VirtualServerUpdate = components["schemas"]["VirtualServerUpdate"];
export type EligibleCapability = components["schemas"]["EligibleCapability"];
export type VirtualServerMapping = components["schemas"]["VirtualServerMapping"];
export type VirtualMappingInput = components["schemas"]["VirtualMappingInput"];
export type VirtualMappingUpdate = components["schemas"]["VirtualMappingUpdate"];
export type VirtualServerValidation = components["schemas"]["VirtualServerValidation"];
export type VirtualServerHealth = components["schemas"]["VirtualServerHealth"];
export type VirtualCredentialCreated = components["schemas"]["VirtualCredentialCreated"];
export type AuditEvent = components["schemas"]["AuditEvent"];
export type ApiErrorCode =
  components["schemas"]["Error"]["error"]["code"];

/** SSO-granted MCP client (connected app) visible in the gateway page. */
export type ConnectedAppInfo = {
  id: string;
  client_name: string;
  scopes: string;
  /** Pinned virtual server (ADR-0007); null = every owned connection. */
  virtual_server_id: string | null;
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
  /** Active virtual servers the grant may optionally be limited to. */
  virtual_servers?: { id: string; name: string }[];
};
