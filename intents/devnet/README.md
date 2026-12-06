# Devnet

The demo runs on devnet under the organization `chewing.glass`. The registry admin and every
upgrade authority is `devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE`.

| Program | Address |
| :-- | :-- |
| registry | `RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky` |
| bunker | `BunkEknzYbuj2hSwqbLbcpMdF5WuaMqUfQXqmCjqheeC` |
| squads-builder | `Sqbdxhm8iPDKepzu9rwNCFLevBeZjB1oSDZhFouLYBr` |
| token-2022-builder | `Tk22pBzCsdH4AcUTTfqRgUAfNufH5frak16PuJUZxHp` |
| program-builder | `ProgsxUXqXPTULNTyRnRyNd9fiPGER3BsLjPH9MN1mc` |
| stake-builder | `StakvrG4XjXkQ9GQYVstZNXQ6fA3eHtJQ4CrrfmzjiA` |
| orca-builder | `WhrfN9jPK87HKgvgGpNVwykWTXcwXDAnYtgZZCbSv3U` |
| kamino-builder | `Kmno87sLqfeVMMXmcvcGcj2HeMk9BvjqDj7D2zjohdu` |
| metaplex-builder | `MpxydA8J2zRA2LGEGZtXp3jYRnDRTfVXyYLFsY5ABhK` |

## Programs

The registry and the bunker name their cluster at build time. A build without `devnet` signs
texts that say `Network: Mainnet`, and its `publish` refuses every devnet implementation. Each
`*-builder` folder is a member of the programs workspace, so `build-sbf.sh` builds a new builder
with no change here.

```sh
cd programs
cargo build-sbf --manifest-path registry/Cargo.toml --features devnet --sbf-out-dir target/deploy/devnet
cargo build-sbf --manifest-path bunker/Cargo.toml --features devnet --sbf-out-dir target/deploy/devnet
cp target/deploy/*_builder.so target/deploy/devnet/
solana program deploy target/deploy/devnet/registry.so --program-id target/deploy/registry-keypair.json -u devnet
```

After each deploy, write the IDLs, so that Solana Explorer decodes the instructions. `devnet/idls.mjs`
builds the IDL of each Anchor program and writes it to the Program Metadata program. It skips a
program that devnet does not hold and an IDL that devnet holds already.

```sh
node devnet/idls.mjs --keypair <admin>
```

## Definitions

`devnet/definitions.mjs` writes `target/devnet/definitions` from `definitions/chewing.glass`. It keeps
only what the chain can run. A labels list keeps its entries that devnet holds, after the entries of
the same list in `devnet/labels`, such as devnet's USDC mint in place of mainnet's.

```sh
node devnet/definitions.mjs
cargo run -p sdp-intents-cli -- lint --root target/devnet/definitions
cargo run -p sdp-intents-cli -- init-registry --rpc https://api.devnet.solana.com --keypair <admin> --admin <admin>
cargo run -p sdp-intents-cli -- apply --rpc https://api.devnet.solana.com --keypair <admin> --root target/devnet/definitions
```

`apply` resumes from the registry's state. Run it again after a failed step.

## Service

```sh
podman build -f crates/service/Dockerfile -t sdp-intents-service .
podman run --rm -p 127.0.0.1:8080:8080 -e INTENTS_RPC=https://api.devnet.solana.com sdp-intents-service
```

`crates/service/cloud-run.yaml` deploys the image to Cloud Run.
