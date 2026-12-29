# Built from the repository root: docker build -f crates/ferrite-mod-registry/Dockerfile .
FROM rust:1-slim AS build
WORKDIR /src
# The root manifest only for the shared crate's workspace settings (edition, lints).
COPY Cargo.toml Cargo.toml
# Every crate the registry's Cargo.lock builds from a path (tests/test_service_images.py checks the list); cargo needs
# an optional dependency's manifest even with its feature off (ferrite-shader-api).
COPY crates/ferrite-mods crates/ferrite-mods
COPY crates/ferrite-release-sign crates/ferrite-release-sign
COPY crates/ferrite-shader-api crates/ferrite-shader-api
COPY crates/ferrite-mod-registry crates/ferrite-mod-registry
RUN cargo build --release --locked --manifest-path crates/ferrite-mod-registry/Cargo.toml

FROM debian:stable-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/crates/ferrite-mod-registry/target/release/ferrite-mod-registry /usr/local/bin/
ENV REGISTRY_DB=/data/registry.sqlite3
# Railway mounts the ratings' volume at /data owned by root: hand it to nobody, then run as nobody (setpriv is
# util-linux's, in every Debian image).
CMD ["sh", "-c", "mkdir -p /data && chown nobody:nogroup /data && exec setpriv --reuid=nobody --regid=nogroup --clear-groups ferrite-mod-registry"]
