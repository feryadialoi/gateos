# Stein-Gate — Blockers

None blocking.

## Deferred / tracked items

1. Provider OAuth lifecycle (authorization code + refresh for Notion/GitHub OAuth-type MCP servers) — Phase 3+ follow-up; MVP supports none/bearer auth types only.
2. Row-Level Security enforcement — roadmap (ADR-0004).
3. 2026-07-28 native lifecycle (server/discover, MRTR, subscriptions) downstream — post-MVP; spec-compliant 400 negotiation covers modern clients meanwhile.
4. Postgres-backed MCP session registry for horizontal scaling — post-MVP.
5. Production KMS envelope encryption — post-MVP (env key acceptable for MVP, documented).
