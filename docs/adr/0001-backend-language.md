# ADR-0001: Backend Language — Rust

## Status
Accepted

## Context
Stein-Gate is a multi-user MCP gateway holding provider credentials and enforcing per-user isolation. The backend must implement MCP server behavior (toward AI clients) and MCP client behavior (toward upstream providers), persist state in PostgreSQL, and enforce strict security requirements (SSRF, authenticated encryption, audit).

## Requirements
- Streamable HTTP MCP transport (server and client roles).
- Long-running, concurrent request handling with strict timeouts.
- Strong typing and explicit error handling for security-critical code.
- Single deployable service (modular monolith).
- Long-term maintainability by a small team.

## Alternatives
1. **Node.js/TypeScript** — official TS SDK is the reference implementation; fast iteration.
2. **Go** — good concurrency; community `mcp-go` SDK is not an official Tier 1 SDK.
3. **Rust** — official SDK `rmcp`; strongest type/memory safety.

## Evidence
- Jev rank (2026-10-17): Rust stack ranked first (relevance 0.95) for production multi-user gateway.
- Jev asked whether the official Rust SDK was mature (probability 0.33 — skeptical). **Verified against official sources and overturned**: `rmcp` was promoted Tier 2 → Tier 1 on 2026-08-21 (MCP PR #3287) with 67/67 server and 50/50 client conformance; `rmcp 3.5.1` released 2026-10-05 tracks the `2026-07-28` spec and stays compatible with `2025-11-25` and earlier.
- Axum 0.8 + tokio are the de-facto standard Rust HTTP stack; SQLx provides async PostgreSQL access.

## Trade-offs
- Rust has slower iteration and a steeper learning curve than TypeScript.
- Ecosystem for web apps is smaller, but the required surface (HTTP, JSON, Postgres, crypto, HTTP client) is fully served by mature crates.
- Compile times are longer; mitigated by keeping a single crate with focused modules.

## Decision
Rust with Axum 0.8, tokio, SQLx 0.8 (PostgreSQL), rmcp 3.x for upstream MCP client connectivity, and a hand-rolled JSON-RPC surface for the downstream gateway endpoint (see ADR-0005).

## Consequences
- Backend code lives in `apps/server/` as a single crate with module boundaries (identity, connections, credentials, gateway, catalog, audit, platform).
- CI must run `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
- No mixed-language backend; any future Node-based MCP proxying stays behind the gateway contract.

## Validation
- `cargo clippy` and `cargo test` pass.
- Integration test exercises the full gateway path against a controlled upstream MCP server.
