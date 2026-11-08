FROM node:22.23.4-alpine AS web
WORKDIR /web
COPY web/package*.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1.98.1-trixie AS chef
ENV CARGO_BUILD_JOBS=2
RUN cargo install cargo-chef --locked
WORKDIR /src

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS build
COPY --from=planner /src/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY . .
RUN cargo build --release -p relayd -p relay-cli

FROM debian:trixie-20261020-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates tini bash curl jq \
 && rm -rf /var/lib/apt/lists/* && useradd -u 10001 -m relay
COPY --from=build /src/target/release/relayd /usr/local/bin/relayd
COPY --from=build /src/target/release/relay /usr/local/bin/relay
COPY --from=web /web/dist /app/web
USER relay
VOLUME ["/data"]
EXPOSE 8080
ENTRYPOINT ["/usr/bin/tini","--","relayd"]
