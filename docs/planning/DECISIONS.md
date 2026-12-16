# GateOS — Decision Log

Append-only log of notable decisions. Full ADRs in docs/adr/.

| Date | Decision | Rationale | Ref |
|---|---|---|---|
| 2026-10-17 | Rust + Axum + rmcp + SQLx + PostgreSQL | rmcp Tier 1 verified (67/67 server, 50/50 client conformance, 3.5.1 Oct 2026); Jev skepticism checked against official sources and overturned | ADR-0001 |
| 2026-10-17 | Google OIDC with state+PKCE+nonce; opaque DB-backed sessions; gateway tokens as SHA-256 verifiers | independent lifecycles, simple revocation, established patterns | ADR-0002 |
| 2026-10-17 | Streamable HTTP only; initialize-based downstream (2025-03-26 → 2025-11-25); no HTTP+SSE | deployed client ecosystem; deprecated transport excluded | ADR-0003 |
| 2026-10-17 | Scoped queries first; RLS deferred | KISS; pool/SET LOCAL complexity now; A/B tests as the gate | ADR-0004 |
| 2026-10-17 | Hand-rolled downstream JSON-RPC; rmcp for upstream clients | narrow auditable surface + broad upstream compatibility | ADR-0005 |
| 2026-10-17 | AES-256-GCM envelope v1:{key_id}:{base64(nonce‖ct‖tag)} | authenticated encryption, rotation-ready | ADR-0002 / security-model |
| 2026-10-17 | MCP protocol sessions in-memory with TTL | ephemeral by protocol; Postgres-backed registry noted for horizontal scaling | ADR-0003 |
| 2026-10-17 | Stable per-owner `slug` at creation; tool names `{slug}__{tool}` | rename-stable, deterministic namespacing | domain-model |
| 2026-10-19 | Virtual servers extend existing `go_`/`gom_` credentials with an optional `virtual_server_id`; paths/ids never authorize | no parallel token scheme; zero-window revocation; legacy global access preserved when scope is NULL | ADR-0007 |
| 2026-10-19 | Virtual mappings route stored `(connection_id, upstream_name)` pairs; fingerprint = SHA-256 of `{name, inputSchema}` | public names never select a route; description-only changes stay cosmetic; structural changes stop serving until accepted | ADR-0007 |
| 2026-10-19 | Virtual capability aliases: generated `{slug}__{tool}`, explicit aliases `[a-z0-9_-]` without `__`, reserved protocol names rejected | collision-safe, stable, protocol-coherent; uniqueness enforced by DB + domain | ADR-0007 |
| 2026-11-22 | Per-user `tool_exposure` (`full` default, `search`); search mode lists only `gateos__search_tools` + `gateos__call_tool`; slug `gateos` reserved | stops large catalogs filling the agent context; proxy works on every MCP client | ADR-0009 |
| 2026-12-07 | `tool_exposure` `code`: lists `gateos__search_tools` (TypeScript declarations) + `gateos__run_code`; programs run in embedded QuickJS (`rquickjs`), each inner call through the ordinary tools/call path | multi-step tasks in one round trip, only the result enters the agent context; no network or files in the sandbox, no V8 | ADR-0010 |
| 2026-12-16 | stdio MCP through a local connector: `gateos connect <slug> -- <cmd>` runs the server on the user's machine and relays its stdio over an outbound WebSocket; `transport_type` `local`, gateway is the rmcp client; offline tools leave `tools/list` (proposed) | no tenant command runs on the VPS, no inbound port on the user's machine, secrets stay local; one MCP client in the system | ADR-0011 |
