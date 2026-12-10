# syntax=docker/dockerfile:1

FROM rust:1.98.1-bookworm AS builder
WORKDIR /src

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY third_party ./third_party
COPY xtask ./xtask

RUN cargo build --release --locked -p flowie-server

FROM debian:bookworm-slim AS runtime
LABEL org.opencontainers.image.title="flowie-server" \
      org.opencontainers.image.description="Self-hosted sync server for Flowie" \
      org.opencontainers.image.source="https://github.com/wesleyel/flowie" \
      org.opencontainers.image.licenses="GPL-3.0-or-later"

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home --home-dir /data flowie

COPY --from=builder /src/target/release/flowie-server /usr/local/bin/flowie-server

USER flowie
WORKDIR /data
VOLUME ["/data"]
EXPOSE 8787

HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
    CMD ["curl", "-fsS", "http://127.0.0.1:8787/v1/health"]

ENTRYPOINT ["flowie-server"]
CMD ["serve", "--db", "/data/flowie-server.sqlite", "--blobs", "/data/blobs", "--listen", "0.0.0.0:8787"]
