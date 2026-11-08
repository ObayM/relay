FROM rust:1.98.1-trixie AS build
ENV CARGO_BUILD_JOBS=2
WORKDIR /src
COPY . .
RUN cargo build --release -p relay-spike

FROM debian:trixie-20261020-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/relay-spike /usr/local/bin/relay-spike
WORKDIR /out
ENTRYPOINT ["relay-spike"]
