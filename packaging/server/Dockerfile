# ferrite-server in a container (docs/server.md, section 3). Build context: the repository root:
#   docker build -f packaging/server/Dockerfile -t ferrite-server .
#
# The image holds none of Minecraft's files. Prepare them on the host from your own Minecraft 26.3
# (ferrite-prepare --prepare, see packaging/PLAY.txt) and mount the folder it writes, read-only:
#   docker run -d --name ferrite -p 25565:25565 --stop-timeout 180 \
#     -v ferrite-data:/data \
#     -v /path/to/.local/ferrite-client/26.3:/opt/ferrite/.local/ferrite-client/26.3:ro \
#     -e FERRITE_EULA=true -e FERRITE_WHITELIST=true -e FERRITE_PLAYERS=Alex,Steve -e FERRITE_OP=Alex \
#     ferrite-server
#
# FERRITE_EULA=true accepts the Minecraft EULA (https://aka.ms/MinecraftEULA) for this server. The first
# start writes /data/server.toml from FERRITE_* (EULA, WORLD, SEED, PORT, WHITELIST, PLAYERS, OP); later
# starts use the file. Manage it with `docker exec ferrite ferrite-server status|cmd|backup|logs ...`.
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY . .
# The server build of the game (no sound, no controllers: it needs neither ALSA nor udev) as ferrite-engine.
RUN cargo build --release --locked -p ferrite-client --no-default-features --bin ferrite-client \
    && cargo build --release --locked -p ferrite-server --bin ferrite-server \
    && mkdir /out && cp target/release/ferrite-client /out/ferrite-engine && cp target/release/ferrite-server /out/

FROM debian:bookworm-slim
RUN useradd --system --home-dir /data --shell /usr/sbin/nologin ferrite \
    && mkdir -p /data /opt/ferrite/.local/ferrite-client \
    && chown ferrite:ferrite /data
COPY --from=build /out/ /opt/ferrite/
ENV PATH=/opt/ferrite:$PATH \
    FERRITE_NO_AUDIO=1
WORKDIR /data
VOLUME /data
EXPOSE 25565
USER ferrite
# SIGTERM makes ferrite-server stop the game cleanly (it saves first): give it --stop-timeout 180.
CMD ["sh", "-c", "test -f server.toml || ferrite-server init --yes || exit 1; exec ferrite-server run"]
