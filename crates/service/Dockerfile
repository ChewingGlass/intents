# syntax=docker/dockerfile:1.7
#
# sdp-intents-service. The build context is the repository root:
#
#     docker build -f crates/service/Dockerfile -t sdp-intents-service .

# Digests are pinned so that rebuilds do not float onto new base images. The runtime image uses the
# Debian release of the build image, because the binary links glibc.
FROM rust:1.99.1-slim-bookworm@sha256:f2c004e3d2d8b547e8cf7ffbc29205385f4e71d23e53e4e383065db5e9f822cd AS builder
WORKDIR /intents

# `rust-toolchain.toml` also lists the wasm32 and thumbv7em targets, which the service does not use.
ENV RUSTUP_TOOLCHAIN=1.99.1

COPY Cargo.toml Cargo.lock rust-toolchain.toml clippy.toml rustfmt.toml ./
COPY crates ./crates
COPY circuits ./circuits
COPY definitions ./definitions
COPY fixtures ./fixtures
COPY programs ./programs

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/intents/target \
    cargo build --release --locked -p sdp-intents-service \
    && cp target/release/sdp-intents-service /usr/local/bin/

FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
COPY --from=builder /usr/local/bin/sdp-intents-service /usr/local/bin/sdp-intents-service

# `INTENTS_RPC` names the RPC, and `INTENTS_WS` its websocket when it is not at the RPC's host.
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/sdp-intents-service", "--listen", "0.0.0.0:8080"]
CMD ["--cluster", "devnet", "--allow-tamper"]
