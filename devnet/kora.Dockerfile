# syntax=docker/dockerfile:1.7
#
# Kora for the devnet bunker wallet, at the revision and with the patch that
# `programs/tools/build-kora.mjs` builds. The build context is the repository root:
#
#     podman build -f devnet/kora.Dockerfile -t intents-kora .
#
# The image holds no key. `INTENTS_KORA_PRIVATE_KEY`, `KORA_API_KEY` and `RPC_URL` come from the
# environment.

# The digests are the ones that `tooling/service/Dockerfile` pins.
FROM rust:1.99.1-slim-bookworm@sha256:f2c004e3d2d8b547e8cf7ffbc29205385f4e71d23e53e4e383065db5e9f822cd AS builder
WORKDIR /kora

# Kora's `rust-toolchain.toml` names a nightly. `build-kora.mjs` builds with stable, and so does this.
ENV RUSTUP_TOOLCHAIN=1.99.1
ARG KORA_REVISION=938b9b26be9a991b0ca591d9b20a8a945843915f

RUN apt-get update \
    && apt-get install -y --no-install-recommends git ca-certificates pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*

RUN git init -q . \
    && git fetch -q --depth 1 https://github.com/solana-foundation/kora.git "$KORA_REVISION" \
    && git checkout -q FETCH_HEAD \
    && test "$(git rev-parse HEAD)" = "$KORA_REVISION"

COPY programs/tools/kora-prefund.patch programs/tools/kora-transfer-hook.patch /tmp/
RUN git apply /tmp/kora-prefund.patch /tmp/kora-transfer-hook.patch

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/kora/target \
    cargo test --locked -p kora-lib --lib -- \
        reconstruct_create_account_allow_prefund mutable_transfer_hook transfer_without_fee_payer \
    && cargo build --release --locked -p kora-cli \
    && cp target/release/kora /usr/local/bin/

# The `cc` image holds the libssl that Kora links.
FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
COPY --from=builder /usr/local/bin/kora /usr/local/bin/kora
COPY devnet/kora.toml devnet/kora-signers.toml /etc/kora/

EXPOSE 18093
ENTRYPOINT ["/usr/local/bin/kora", "--config", "/etc/kora/kora.toml", "rpc", "start", "--signers-config", "/etc/kora/kora-signers.toml"]
CMD ["--port", "18093"]
