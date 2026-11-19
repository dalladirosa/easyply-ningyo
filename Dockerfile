# career-server: build the API binary in a slim image. Fly/fly.toml drives it;
# `docker compose` uses this for the optional `server` service too.
FROM rust:1.89-slim-bookworm AS build
WORKDIR /src
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --release -p career-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/career-server /usr/local/bin/career-server
ENV BIND_ADDR=0.0.0.0:8080
EXPOSE 8080
CMD ["career-server", "serve"]
