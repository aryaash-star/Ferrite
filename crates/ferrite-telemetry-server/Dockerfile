# Built from the repository root: docker build -f crates/ferrite-telemetry-server/Dockerfile .
FROM rust:1-slim AS build
WORKDIR /src
# The root manifest only for the shared crate's workspace settings (edition, lints).
COPY Cargo.toml Cargo.toml
# Every crate the server's Cargo.lock builds from a path (tests/test_service_images.py checks the list).
COPY crates/ferrite-addresses crates/ferrite-addresses
COPY crates/ferrite-core crates/ferrite-core
COPY crates/ferrite-hooks crates/ferrite-hooks
COPY crates/ferrite-platform crates/ferrite-platform
COPY crates/ferrite-system crates/ferrite-system
COPY crates/ferrite-telemetry crates/ferrite-telemetry
COPY crates/ferrite-telemetry-server crates/ferrite-telemetry-server
RUN cargo build --release --locked --manifest-path crates/ferrite-telemetry-server/Cargo.toml

FROM debian:stable-slim
COPY --from=build /src/crates/ferrite-telemetry-server/target/release/ferrite-telemetry-server /usr/local/bin/
# Railway's proxy sets X-Real-IP to the client's address; it is the header the server read first before
# FERRITE_TELEMETRY_CLIENT_IP_HEADER existed, so this keeps the same address for the rate limits (README "Hosting").
ENV FERRITE_TELEMETRY_DB=/data/telemetry.sqlite3 FERRITE_TELEMETRY_TRUST_PROXY=1 \
    FERRITE_TELEMETRY_CLIENT_IP_HEADER=x-real-ip
CMD ["ferrite-telemetry-server"]
