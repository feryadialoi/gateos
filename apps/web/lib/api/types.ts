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
export type AuditEvent = components["schemas"]["AuditEvent"];
export type ApiErrorCode =
  components["schemas"]["Error"]["error"]["code"];
