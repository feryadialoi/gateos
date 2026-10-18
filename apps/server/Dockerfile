# Stein-Gate server — multi-stage build (Phase 8).
FROM rust:1.95-slim AS builder
WORKDIR /build

# Cache the dependency graph: manifests first, then sources.
COPY apps/server/Cargo.toml apps/server/Cargo.lock* ./
RUN cargo fetch || true

COPY apps/server/ ./
RUN --mount=type=cache,target=/build/target \
    --mount=type=cache,target=/usr/local/cargo/registry \
    cargo build --release && \
    cp target/release/stein-gate-server /build/stein-gate-server

FROM debian:12-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
RUN useradd --system --no-create-home stein
COPY --from=builder /build/stein-gate-server /usr/local/bin/stein-gate-server
USER stein
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/stein-gate-server"]
