# ADR-0006: OpenTelemetry OTLP Trace Export — tonic gRPC, env-gated

## Status
Accepted

## Context
Phase 7 (PLAN §Approx lines 1545–1583) requires OpenTelemetry traces that can follow a request across the management API, the gateway `/mcp` JSON-RPC dispatch, and the upstream MCP client call, while keeping default (unset-configuration) behavior byte-identical to today and guaranteeing that no credentials, tokens, session ids, or tool arguments ever land in telemetry.

## Requirements
- Zero runtime overhead (no exporter, no background export task) when tracing is not configured.
- One environment variable turns export on (`STEIN_GATE_OTEL_EXPORTER_OTLP_ENDPOINT`, e.g. `http://localhost:4317`).
- Exporter protocol must be stable and current with the existing stack (tokio 1.x, tracing 0.1, tracing-subscriber 0.3).
- Spans must nest so one trace covers `http.request` → `mcp.dispatch` → `mcp.tool_execution` → `mcp.upstream_call`.

## Alternatives
1. **The official opentelemetry / opentelemetry-otlp crates (chosen)** — maintained by the OpenTelemetry Rust SIG, mature tonic gRPC transport, official `tracing-opentelemetry` bridge (tokio-rs).
2. **init-tracing-opentelemetry helper crate** — convenience wrapper adds an extra dependency indirection and covers init we already own; no added value for one gated code path.
3. **stdout/file exporter first, collector later** — does not satisfy "traces can follow gateway execution" end-to-end in a real deployment.

## Decision
- Add `opentelemetry 0.33.1`, `opentelemetry_sdk 0.33.1` (trace only), `opentelemetry-otlp 0.33.1` (gRPC via tonic, feature `grpc-tonic`), `tracing-opentelemetry 0.34.0` (trace only) — the current stable pairings as of the upgrade snapshot.
- Export enabled solely by `STEIN_GATE_OTEL_EXPORTER_OTLP_ENDPOINT`; unset ⇒ no exporter is built, no provider registered, no background thread spawned. A bad endpoint URL logs a startup error and continues without traces (telemetry never breaks the service).
- A `TelemetryGuard` held for the process lifetime flushes buffered spans (batch processor) on shutdown.
- Span inventory: `http.request` (route template, method, status class), `mcp.dispatch` (JSON-RPC method), `mcp.tool_execution` (tool namespace, tool name, outcome, error kind), `mcp.upstream_call` (tool name, outcome) in the upstream client.
- Sensitive-data rule (enforced by unit tests on the span-attribute surface): only bounded attributes above; never bearer tokens, session ids, connection ids as raw values, or tool arguments.

## Trade-offs
- OTLP/gRPC (tonic) pulls tonic + prost into the dependency tree; rejected http/protobuf because tonic is the most battle-tested transport in the otel-rust ecosystem and matches the collector convention of port 4317.
- `opentelemetry_sdk`'s `testing` feature (in-memory span exporter) is enabled via a dev-dependency so the sensitive-data tests compile into the test binary only.
- Context propagation into upstream HTTP calls is not injected (`traceparent` headers) because rmcp's streamable-http transports don't expose per-request header hooks; a gateway-side trace still chains end-to-end internally. True cross-service trace stitching requires an rmcp transport wrapper or tracing-aware reqwest middleware — deferred.
- OTEL_EXPORTER_* standard variables are respected by the exporter for protocol/headers; our variable only controls the endpoint and whether export is on.

## Consequences
- Operators enable tracing with one env var; dashboards see one trace per gateway request with bounded attributes.
- Dependency tree grows; acceptable for an ops-facing deliverable, code compiles and runs identically when the variable is unset.

## Validation
- `cargo test`: unit tests assert the planned Prometheus metric names render, tool metrics use sanitized 64-char-bounded namespace labels, upstream/active-connection metrics render, and exported spans contain no sensitive attribute names; full integration suites (client_oauth, gateway_protocol, live_provider_smoke, provider_oauth, tenant_isolation) pass against the test database.
- `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` are clean.
