# Server image. The desktop app is built natively on Windows, never in here.
# Needs API_TOKEN and DATABASE_URL at run time; migrations run when the server starts.
FROM rust:1.100-slim-trixie AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential cmake \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked -p gamelog-server

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 gamelog
COPY --from=build /app/target/release/gamelog-server /usr/local/bin/gamelog-server
USER gamelog
ENV BIND_ADDR=0.0.0.0:8080
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=40s CMD ["gamelog-server", "healthcheck"]
CMD ["gamelog-server"]
