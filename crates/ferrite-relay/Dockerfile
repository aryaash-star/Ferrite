# The Play with friends relay, for anyone to run (docs/play-with-friends.md, "Running your own relay").
# Build context: the repository root (the workspace's manifests and lockfile):
#   docker build -f crates/ferrite-relay/Dockerfile -t ferrite-relay .
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p ferrite-relay \
    && cp target/release/ferrite-relay /ferrite-relay

FROM debian:bookworm-slim
COPY --from=build /ferrite-relay /usr/local/bin/ferrite-relay
ENV PORT=7000
EXPOSE 7000
USER nobody
CMD ["ferrite-relay"]
