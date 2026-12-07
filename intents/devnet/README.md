# Devnet

The demo runs on devnet under the organization `chewing.glass`. The registry admin and every
upgrade authority is `devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE`.

| Program | Address |
| :-- | :-- |
| registry | `RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky` |
| bunker | `BunkZidGvKuTyPBG1CuTURiA22ExLEb8y54HnK9zpnB3` |
| squads-builder | `Sqbdxhm8iPDKepzu9rwNCFLevBeZjB1oSDZhFouLYBr` |
| token-2022-builder | `Tk22pBzCsdH4AcUTTfqRgUAfNufH5frak16PuJUZxHp` |
| program-builder | `ProgsxUXqXPTULNTyRnRyNd9fiPGER3BsLjPH9MN1mc` |
| stake-builder | `StakvrG4XjXkQ9GQYVstZNXQ6fA3eHtJQ4CrrfmzjiA` |
| orca-builder | `WhrfN9jPK87HKgvgGpNVwykWTXcwXDAnYtgZZCbSv3U` |
| kamino-builder | `Kmno87sLqfeVMMXmcvcGcj2HeMk9BvjqDj7D2zjohdu` |
| metaplex-builder | `MpxydA8J2zRA2LGEGZtXp3jYRnDRTfVXyYLFsY5ABhK` |

## RPC

Each script here reads the devnet RPC from `RPC_URL` and `RPC_KEY`, as the root README says. `--doppler`
or `DOPPLER=1` runs it under `doppler run` with the config `dev_personal`. `DOPPLER_CONFIG` names
another config, such as a later mainnet config with the same variable names. The scripts check the
RPC's genesis hash, so a mainnet `RPC_URL` stops a devnet script. `scripts/rpc.mjs` runs any other
command, such as the CLI, with the RPC in its environment.

```sh
node scripts/rpc.mjs devnet --doppler -- cargo run -p sdp-intents-cli -- plan --keypair <admin> --root target/devnet/definitions
```

## Programs

The registry and the bunker name their cluster at build time. A build without `devnet` signs
texts that say `Network: Mainnet`, and its `publish` refuses every devnet implementation. Each
`*-builder` folder is a member of the programs workspace, so the loop below builds a new builder
with no change here.

Deploy only a verified build. The bytes of a `build-sbf.sh` build depend on the folder of the
repository, because cargo hashes the absolute path of each crate outside `programs/` into the crate
hash that names its symbols. `programs/verified-build.sh` builds the commit at HEAD with Solana
Verified Builds, in an image that builds at `/build`. Two builds of one commit give the same bytes
on any machine. It needs `solana-verify` and Docker or Podman.

```sh
cargo install solana-verify --version 0.5.2 --locked
cd programs
./verified-build.sh registry target/verified/devnet --features devnet
./verified-build.sh bunker target/verified/devnet --features devnet
for builder in *-builder; do ./verified-build.sh "${builder//-/_}" target/verified/devnet; done
solana program deploy target/verified/devnet/registry.so --program-id target/deploy/registry-keypair.json -u devnet
solana-verify get-program-hash -u devnet RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky
```

The last command prints the hash of the deployed program. It must equal the hash that
`verified-build.sh` printed.

### Verify record

After a deploy, the upgrade authority writes a verify record to the OtterSec Verify program
`verifycLy8mB96wd9wqq3WDXQwM4oU6r42Th37Db9fC`. The record names the repository, the commit and the
build arguments. `chewing.glass/bpf.program.upgrade` reads it and shows the repository and the
commit. Devnet holds the Verify program, so the record works there. The OtterSec remote service
checks only mainnet programs, so a devnet record has no remote check.

`verify-from-repo` clones the pushed commit, builds it again and compares the hash with the deployed
program. It asks before it writes the record. The build arguments must be the ones that
`verified-build.sh` uses. Podman needs a `docker` link to `podman` on the `PATH`.

```sh
solana-verify verify-from-repo -u devnet -k <admin> --program-id RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky \
  https://github.com/ChewingGlass/intents --commit-hash <commit> \
  --mount-path intents --workspace-path intents/programs --library-name registry \
  --base-image <the image in verified-build.sh> --arch v3 -- --features devnet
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
The generator replaces an existing output only when its files match its generation manifest.
Use a new output directory for a tree from an older generator or for one with local edits.

```sh
node devnet/definitions.mjs
cargo run -p sdp-intents-cli -- lint --root target/devnet/definitions
node scripts/rpc.mjs devnet -- cargo run -p sdp-intents-cli -- init-registry --keypair <admin> --admin <admin>
node scripts/rpc.mjs devnet -- cargo run -p sdp-intents-cli -- apply --keypair <admin> --root target/devnet/definitions
```

`apply` resumes from the registry's state. Run it again after a failed step.

## Service

`devnet/start.mjs` starts Kora on port 18093 and the service on `127.0.0.1:8790`, in the foreground.
`KORA_DIR` holds the fee payer `fee-payer.json` and the relay's `api-key`, and defaults to
`target/devnet/kora`. `KORA_BIN` defaults to `target/kora-bin/kora`, which `programs/tools/build-kora.mjs`
builds. The logs in `target/devnet` show `<redacted>` in place of the RPC.

```sh
KORA_DIR=<folder with fee-payer.json> node devnet/start.mjs --doppler
```

The container reads the RPC from `INTENTS_RPC`:

```sh
podman build -f crates/service/Dockerfile -t sdp-intents-service .
podman run --rm -p 127.0.0.1:8080:8080 -e INTENTS_RPC=https://api.devnet.solana.com sdp-intents-service
```

`crates/service/cloud-run.yaml` deploys the image to Cloud Run.
