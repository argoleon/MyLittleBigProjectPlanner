# Development image of the Rust backend: toolchain, sqlx-cli, watchexec,
# cargo-deny and oasdiff.
# Used by the `backend` (one-off commands: build, lint, test, migrate) and
# `api` (server with live reload) services of deploy/compose.dev.yaml.
# Nothing in it is shipped: production images come with L01-US06.

# CI pulls it from ghcr.io, tagged with this file's hash, instead of
# compiling the tools on every run (`just ci-dev-image`).

# Keep in sync with backend/rust-toolchain.toml.
FROM rust:1.99.1-trixie
LABEL org.opencontainers.image.source="https://github.com/argoleon/MyLittleBigProjectPlanner" \
      org.opencontainers.image.description="Development toolchain of My Little Big Project Planner (not shipped)"

RUN rustup component add rustfmt clippy \
    && apt-get update \
    && apt-get install -y --no-install-recommends procps jq \
    && rm -rf /var/lib/apt/lists/*

# Tools are installed in /usr/local/cargo/bin, outside the CARGO_HOME volume.
# sqlx-cli 0.9 ships no lock file, so --locked does not apply to it.
RUN cargo install sqlx-cli@0.9.0 --no-default-features --features postgres \
    && cargo install --locked watchexec-cli \
    && cargo install --locked cargo-deny@0.20.2 \
    && rm -rf /usr/local/cargo/registry /usr/local/cargo/git

# oasdiff (Apache-2.0) compares the OpenAPI contract with the one of the last
# release (`just contract-check`). Release binary, checked against the
# checksums of its release page.
ARG OASDIFF_VERSION=1.41.0
ARG TARGETARCH
RUN case "${TARGETARCH:-amd64}" in \
      amd64) sum=96365453163118e6503eb71742643d9ee67f91aedbaadd1a1ce9c6213e3b71c7 ;; \
      arm64) sum=8d4b8ddd467440885675db918e229ab8db330111c6428eb864e7eb766a7f4071 ;; \
      *) echo "no oasdiff for ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
    && archive="oasdiff_${OASDIFF_VERSION}_linux_${TARGETARCH:-amd64}.tar.gz" \
    && curl -fsSL -o "/tmp/${archive}" \
       "https://github.com/oasdiff/oasdiff/releases/download/v${OASDIFF_VERSION}/${archive}" \
    && echo "${sum}  /tmp/${archive}" | sha256sum -c - \
    && tar -xzf "/tmp/${archive}" -C /usr/local/bin oasdiff \
    && rm "/tmp/${archive}" \
    && oasdiff --version

# Commands run with the host user's uid (see the justfile), so files created
# in the bind-mounted repository belong to the developer. These directories
# are mounted as named volumes; Docker copies their permissions on first use.
ENV CARGO_HOME=/cargo \
    CARGO_TARGET_DIR=/cargo-target \
    HOME=/home/dev \
    PATH=/usr/local/cargo/bin:$PATH
RUN mkdir -p /cargo /cargo-target /home/dev \
    && chmod 1777 /cargo /cargo-target /home/dev

WORKDIR /workspace/backend
