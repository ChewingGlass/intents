// Runs one Playwright spec file against the wallet, with the environment of the smoke suite:
//
//     node scripts/wallet-spec.mjs <spec> [--config-from <checkout>] [--url <wallet>] [--public]
//                                  [-- <playwright arguments>]
//
// The browser settings come from `devnet/local-config.mjs` of `--config-from`, which defaults to
// this checkout. A new worktree has no `devnet/.env.local`, so point it at a checkout that has one.
// The page's public devnet RPC calls go through the RPC door of `scripts/ship.mjs`, which runs this
// script under Doppler. `--public` uses public devnet, which rate-limits. The spec imports `test`
// from `apps/wallet/e2e/wallet.ts`, and it may live outside the repository.

import { spawn, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import { CLUSTERS } from "./rpc.mjs";
import { openRpcDoor } from "./ship/rpc-door.mjs";

const REPO = new URL("..", import.meta.url).pathname.replace(/\/$/, "");
const KEY_ORIGIN = "http://localhost:5180";
const PUBLIC_DEVNET = CLUSTERS.devnet.publicRpc;

const end = process.argv.indexOf("--");
const own = end === -1 ? process.argv.slice(2) : process.argv.slice(2, end);
const playwrightArgs = end === -1 ? [] : process.argv.slice(end + 1);
const { values: args, positionals } = parseArgs({
  args: own,
  allowPositionals: true,
  options: {
    "config-from": { type: "string", default: REPO },
    url: { type: "string" },
    public: { type: "boolean" },
  },
});

function fail(message) {
  console.error(`wallet-spec: ${message}`);
  process.exit(1);
}

const hasDoppler = () => spawnSync("doppler", ["--version"], { stdio: "ignore" }).status === 0;

/// The page's RPC: the private devnet RPC behind the door, or public devnet.
async function pageRpc() {
  if (args.public || !hasDoppler()) {
    console.error(
      `RPC: public devnet ${PUBLIC_DEVNET}. It rate-limits, so a case can fail with 429. Run it again.`
    );
    return { env: (extra) => ({ ...process.env, ...extra }), rpc: PUBLIC_DEVNET };
  }

  process.env.DOPPLER = "1";
  const door = await openRpcDoor();
  return { env: door.proxyEnv, rpc: door.proxy };
}

/// The smoke variables of `checkout`, from its environment file and this process.
async function smokeEnv(checkout) {
  const module = join(resolve(checkout), "devnet/local-config.mjs");
  if (!existsSync(module)) fail(`${checkout} is not a checkout of intents. It has no ${module}.`);

  const { localConfig } = await import(pathToFileURL(module).href);
  const config = localConfig();
  if (!("WALLET_SMOKE_LIBS" in config.smokeEnv)) {
    fail(
      `${config.file} sets no WALLET_SMOKE_LIBS, so the browser has no libraries. Pass ` +
        "--config-from <checkout> for a checkout whose devnet/.env.local sets it, such as the main " +
        "checkout. Set WALLET_SMOKE_LIBS= when this host has the libraries."
    );
  }

  return { smoke: config.smokeEnv, file: config.file };
}

/// Refuses a profile path that does not exist. Without a profile, the fixture seeds a new key.
function checkProfile(smoke, file) {
  const profile = smoke.WALLET_SMOKE_PROFILE;
  if (profile && !existsSync(profile)) {
    fail(
      `WALLET_SMOKE_PROFILE names ${profile}, which does not exist. Fix the path, or unset it in ` +
        `the environment and in ${file}.`
    );
  }

  if (!profile) {
    const funder = process.env.WALLET_SMOKE_FUNDER ?? join(homedir(), ".config/solana/id-dev.json");
    console.error(
      `Profile: none, so the run seeds a new test key and funds its vault with 0.06 devnet SOL from ${funder}.`
    );
  }
}

async function checkWallet(url) {
  try {
    await fetch(url, { signal: AbortSignal.timeout(5000) });
  } catch {
    fail(`no wallet answers at ${url}. Start it with \`pnpm --filter intents-wallet dev\`.`);
  }
}

async function main() {
  const [specPath] = positionals;
  if (positionals.length !== 1) fail("name one spec file.");

  const spec = resolve(specPath);
  if (!existsSync(spec)) fail(`${spec} does not exist.`);

  const { env, rpc } = await pageRpc();
  const { smoke, file } = await smokeEnv(args["config-from"]);
  checkProfile(smoke, file);

  const url = args.url ?? smoke.WALLET_URL ?? KEY_ORIGIN;
  await checkWallet(url);

  const command = ["exec", "playwright", "test", "-c", "e2e/spec.config.ts", ...playwrightArgs];
  const child = spawn("pnpm", command, {
    cwd: join(REPO, "apps/wallet"),
    stdio: "inherit",
    env: env({ ...smoke, WALLET_URL: url, WALLET_SMOKE_RPC: rpc, WALLET_SPEC: spec }),
  });
  child.on("close", (code) => process.exit(code ?? 1));
}

await main();
