# Build context is home-bridge/: docker build -f exporter/Dockerfile home-bridge
# Ignore rules: exporter/Dockerfile.dockerignore (read by BuildKit).
FROM rust:1.100.0-slim-trixie@sha256:24516ae4487ab804e3db145c93f7240e58e225587ab9b7c62ea31a218727bf67 AS build
WORKDIR /src
# The whole workspace must resolve, so every member's manifest and sources are copied.
COPY Cargo.toml Cargo.lock ./
COPY contracts ./contracts
COPY announcer-mac/Cargo.toml ./announcer-mac/
COPY announcer-mac/src ./announcer-mac/src
COPY exporter/Cargo.toml ./exporter/
COPY exporter/src ./exporter/src
RUN cargo build --release --locked -p exporter

FROM debian:trixie-20261218-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
COPY --from=build /src/target/release/exporter /usr/local/bin/exporter
# Root, on purpose: homebridge/homebridge runs Homebridge as root by default and
# HAP-NodeJS writes persist/ files with mode 0600, so only uid 0 can read them.
# Mount the storage read-only and drop capabilities; see README.md.
USER 0:0
ENTRYPOINT ["/usr/local/bin/exporter"]
