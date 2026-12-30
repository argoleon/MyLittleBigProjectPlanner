# syntax=docker/dockerfile:1
#
# The load test tools (backend/crates/loadtest, L17-US01): `seed` writes the
# volume dataset, `load` runs the Goose scenarios against the stack. Built
# by `just load-test` only: never published, never part of a release (the
# release images build api, worker and mcp alone).
#
#   docker build -f deploy/docker/loadtest.Dockerfile -t mlbpp-local/loadtest:local .
#
# The same layout as backend.Dockerfile: the dependencies compiled in a
# layer of their own (cargo-chef), which a registry cache keeps in CI.

ARG RUST_IMAGE=rust:1.99.1-trixie@sha256:8a4e90c7946b74626488b1446f712c0fe0ed1a596cbd3d871684bc9c5433ae07
ARG RUNTIME_IMAGE=gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd

FROM ${RUST_IMAGE} AS chef
RUN cargo install --locked cargo-chef@0.1.78 \
    && rm -rf /usr/local/cargo/registry
WORKDIR /src

FROM chef AS plan
COPY backend/ ./
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS build
COPY --from=plan /src/recipe.json recipe.json
RUN cargo chef cook --release --locked -p loadtest --bins --recipe-path recipe.json
COPY backend/ ./
ENV SQLX_OFFLINE=true
RUN cargo build --release --locked -p loadtest --bins \
    && mkdir -p /out \
    && cp target/release/seed target/release/load /out/

FROM ${RUNTIME_IMAGE}
LABEL org.opencontainers.image.title="mlbpp-loadtest" \
      org.opencontainers.image.description="Load test tools of My Little Big Project Planner (not shipped)" \
      org.opencontainers.image.licenses="AGPL-3.0-only"
USER nonroot:nonroot
COPY --from=build /out/seed /out/load /usr/local/bin/
WORKDIR /work
