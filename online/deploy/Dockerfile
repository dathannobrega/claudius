# syntax=docker/dockerfile:1
# The server of Claudius Online: `claudius-world` and the simulation of the cities. From the root of the repository:
#
#   docker build -f online/deploy/Dockerfile -t claudius-world .

FROM rust:1.90-slim-trixie AS build
ARG JOBS=default
WORKDIR /claudius
COPY CMakeLists.txt ./
COPY src src
COPY ext ext
COPY online online
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/claudius/online/target \
    cd online && cargo build --release --locked --jobs "$JOBS" -p claudius-world -p claudius-sim-worker \
    && mkdir /programs && cp target/release/claudius-world target/release/claudius-sim-worker /programs

FROM debian:trixie-slim
RUN useradd --system --uid 29073 --home-dir /claudius claudius && install -d -o claudius /claudius/data
WORKDIR /claudius
COPY --from=build /programs/ /usr/local/bin/
COPY res/maps res/maps
COPY online/config online/config
USER claudius
# the key of the server: whoever loses it loses the trust of the players
VOLUME /claudius/data
EXPOSE 29073/udp 29073/tcp
HEALTHCHECK --interval=15s --timeout=5s --start-period=60s CMD ["bash", "-c", \
    "exec 3<>/dev/tcp/127.0.0.1/29080 && printf 'GET /healthz HTTP/1.1\\r\\n\\r\\n' >&3 && grep -q '200 OK' <&3"]
ENTRYPOINT ["claudius-world", "--config", "online/config/world.toml"]
CMD ["run"]
