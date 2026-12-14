// The RPC of the intents scripts. `RPC_URL` names it. It comes from the environment, from
// `doppler run`, or from `.env.local` at the repository root, and the environment wins over the
// file. `RPC_KEY`, when it is set, attaches to `RPC_URL` as its `api-key` query, unless the URL
// holds one. Without `RPC_URL`, devnet uses its public RPC and mainnet stops. A child process gets
// the URL in its environment only, so `ps` never shows it.
//
// `DOPPLER=1` or `--doppler` runs the script again under `doppler run`, with the project `intents`
// and the cluster's config. `DOPPLER_CONFIG` names another config, and `DOPPLER_SCOPE` the folder
// whose Doppler login or token to use. `resolveUpstream` gives the mainnet RPC that an e2e surfnet
// forks, from `MAINNET_RPC_URL` and `RPC_KEY`. Under Doppler, it reads them from devnet's config.
// As a command, it runs another command with the RPC:
//
//     node scripts/rpc.mjs devnet [--doppler] -- cargo run -p sdp-intents-cli -- apply ...

import { execFileSync, spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { parseEnv } from "node:util";

const ENV_FILE = new URL("../.env.local", import.meta.url).pathname;
const DOPPLER_PROJECT = "intents";
const WRAPPED = "INTENTS_DOPPLER_WRAPPED";
const PUBLIC_MAINNET_RPC = "https://api.mainnet-beta.solana.com";

/// A cluster without `publicRpc` needs `RPC_URL`. A cluster without `dopplerConfig` needs
/// `DOPPLER_CONFIG`.
export const CLUSTERS = {
  devnet: {
    // biome-ignore lint/security/noSecrets: The value is devnet's public genesis hash.
    genesis: "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG",
    publicRpc: "https://api.devnet.solana.com",
    /// The wallet reviews each text against this second host. It needs no key.
    reviewRpc: "https://solana-devnet.api.onfinality.io/public",
    dopplerConfig: "dev_personal",
  },
  mainnet: {
    // biome-ignore lint/security/noSecrets: The value is mainnet's public genesis hash.
    genesis: "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
    publicRpc: undefined,
    reviewRpc: undefined,
    dopplerConfig: undefined,
  },
};

/// The arguments of this process before a `--`, which belong to the script and not to a command.
const ownArguments = () => {
  const end = process.argv.indexOf("--");
  return end === -1 ? process.argv : process.argv.slice(0, end);
};

function runUnderDoppler(cluster) {
  const asked = process.env.DOPPLER === "1" || ownArguments().includes("--doppler");
  if (!asked || process.env[WRAPPED] === "1") return;

  const config = process.env.DOPPLER_CONFIG || CLUSTERS[cluster].dopplerConfig;
  if (!config) throw new Error(`Doppler has no config for ${cluster}. Set DOPPLER_CONFIG.`);

  const scope = process.env.DOPPLER_SCOPE ? ["--scope", process.env.DOPPLER_SCOPE] : [];
  const doppler = ["run", ...scope, "--project", DOPPLER_PROJECT, "--config", config, "--"];
  console.error(`RPC: doppler ${doppler.join(" ")} node ${process.argv.slice(1).join(" ")}`);

  const result = spawnSync("doppler", [...doppler, process.execPath, ...process.argv.slice(1)], {
    stdio: "inherit",
    env: { ...process.env, [WRAPPED]: "1" },
  });
  if (result.error) throw new Error(`doppler did not run: ${result.error.message}`);

  process.exit(result.status ?? 1);
}

/// Loads `.env.local`. A variable that the environment sets already keeps its value.
function loadEnvLocal() {
  let text;
  try {
    text = readFileSync(ENV_FILE, "utf8");
  } catch (error) {
    if (error.code === "ENOENT") return;
    throw error;
  }

  for (const [name, value] of Object.entries(parseEnv(text))) {
    if (!process.env[name]) process.env[name] = value;
  }
}

/// Where the variable `name` comes from. It must run before `loadEnvLocal`.
function sourceOf(name) {
  if (!process.env[name]) return ".env.local";

  return process.env[WRAPPED] === "1" ? "Doppler" : "the environment";
}

function withKey(url, key) {
  if (!key || url.includes("api-key=")) return url;

  const keyed = new URL(url);
  keyed.searchParams.set("api-key", key);
  return keyed.href;
}

async function expectCluster(url, cluster, name = "RPC_URL") {
  let answer;
  try {
    const response = await fetch(url, {
      method: "POST",
      signal: AbortSignal.timeout(10_000),
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "getGenesisHash" }),
    });
    answer = (await response.json()).result;
  } catch (error) {
    throw new Error(
      `The RPC in ${name} did not answer getGenesisHash: ${redactor(url)(error.message)}`
    );
  }

  const found = Object.keys(CLUSTERS).find((name) => CLUSTERS[name].genesis === answer);
  if (found !== cluster)
    throw new Error(`${name} names ${found ?? "an unknown cluster"}, not ${cluster}`);
}

/// The RPC URL for `cluster`, with its key. It prints its source in one line and never the URL.
export async function resolveRpc(cluster) {
  if (!CLUSTERS[cluster])
    throw new Error(`${cluster} is not one of ${Object.keys(CLUSTERS).join(", ")}`);

  runUnderDoppler(cluster);
  const source = sourceOf("RPC_URL");
  loadEnvLocal();

  const { RPC_URL: url, RPC_KEY: key } = process.env;
  const { publicRpc } = CLUSTERS[cluster];
  if (!url) {
    if (key)
      throw new Error("RPC_KEY is set, but RPC_URL is not. The key attaches only to RPC_URL.");
    if (!publicRpc)
      throw new Error(`Set RPC_URL to a ${cluster} RPC. ${cluster} has no public default.`);

    console.error(`RPC: the public ${cluster} RPC ${publicRpc}. Set RPC_URL to use another.`);
    return publicRpc;
  }

  const keyed = withKey(url, key);
  await expectCluster(keyed, cluster);
  console.error(`RPC: RPC_URL from ${source}${key ? " with RPC_KEY" : ""}, checked as ${cluster}.`);
  return keyed;
}

/// The mainnet RPC that a surfnet forks, and its source in words. `E2E_UPSTREAM` is used as it is.
/// Else `MAINNET_RPC_URL` with `RPC_KEY` is checked as mainnet. Else the public mainnet RPC is used.
export async function resolveUpstream() {
  runUnderDoppler("devnet");
  const source = sourceOf("MAINNET_RPC_URL");
  loadEnvLocal();

  const { E2E_UPSTREAM: explicit, MAINNET_RPC_URL: url, RPC_KEY: key } = process.env;
  if (explicit) return { url: explicit, source: "E2E_UPSTREAM" };
  if (!url)
    return { url: PUBLIC_MAINNET_RPC, source: `the public mainnet RPC ${PUBLIC_MAINNET_RPC}` };

  const keyed = withKey(url, key);
  await expectCluster(keyed, "mainnet", "MAINNET_RPC_URL");
  return { url: keyed, source: `MAINNET_RPC_URL from ${source}${key ? " with RPC_KEY" : ""}` };
}

/// The environment of a child process that uses `url`. The key is in `url`, so `RPC_KEY` stays out.
export function rpcEnv(url, extra = {}) {
  const { RPC_KEY: _, ...rest } = process.env;
  return { ...rest, RPC_URL: url, INTENTS_RPC: url, ...extra };
}

/// Replaces every URL on the RPC's host, and its key, with `<redacted>`.
export function redactor(url) {
  const { host, searchParams } = new URL(url);
  const onHost = new RegExp(
    `([a-z]+://${host.replaceAll(/[.*+?^${}()|[\]\\]/g, "\\$&")})[^\\s"'<>,]*`,
    "gi"
  );
  const secrets = [searchParams.get("api-key"), process.env.RPC_KEY].filter(Boolean);

  return (text) =>
    secrets.reduce(
      (hidden, secret) => hidden.replaceAll(secret, "<redacted>"),
      text.replaceAll(onHost, "$1/<redacted>")
    );
}

/// Writes each line of `stream` to `out` with the RPC redacted.
export function pipeRedacted(stream, out, redact) {
  createInterface({ input: stream, crlfDelay: Number.POSITIVE_INFINITY }).on("line", (line) =>
    out.write(`${redact(line)}\n`)
  );
}

/// A Solana CLI config of mode 600 that names `url`, removed when the process exits. `solana` reads
/// it through `--config`. `program-metadata` reads only `~/.config/solana/cli/config.yml`, so its
/// child runs with `env`, whose `HOME` is the config's folder.
export function solanaConfig(url) {
  const home = mkdtempSync(join(tmpdir(), "intents-rpc-"));
  const folder = join(home, ".config/solana/cli");
  mkdirSync(folder, { recursive: true, mode: 0o700 });

  const path = join(folder, "config.yml");
  const keypair = join(homedir(), ".config/solana/id.json");
  const fields = [
    `json_rpc_url: ${JSON.stringify(url)}`,
    'websocket_url: ""',
    `keypair_path: ${JSON.stringify(keypair)}`,
    "address_labels: {}",
    "commitment: confirmed",
  ];
  writeFileSync(path, `${fields.join("\n")}\n`, { mode: 0o600 });

  const remove = () => rmSync(home, { recursive: true, force: true });
  process.once("exit", remove);
  for (const signal of ["SIGINT", "SIGTERM"]) process.once(signal, () => process.exit(130));

  // The `solana` CLI reads a config that lacks a field as its default, which is mainnet.
  const read = execFileSync("solana", ["config", "get", "json_rpc_url", "--config", path], {
    encoding: "utf8",
  });
  if (!read.includes(url))
    throw new Error("The solana CLI does not read the RPC from its temporary config");

  const env = {
    ...rpcEnv(url),
    HOME: home,
    npm_config_cache: process.env.npm_config_cache ?? join(homedir(), ".npm"),
    npm_config_userconfig: process.env.npm_config_userconfig ?? join(homedir(), ".npmrc"),
  };
  return { path, env };
}

if (import.meta.main) {
  const [cluster, ...rest] = process.argv.slice(2);
  const command = rest.includes("--") ? rest.slice(rest.indexOf("--") + 1) : [];
  if (command.length === 0) {
    console.error(
      "usage: node scripts/rpc.mjs <devnet|mainnet> [--doppler] -- <command> [arguments]"
    );
    process.exit(2);
  }

  const url = await resolveRpc(cluster);
  const redact = redactor(url);
  const child = spawn(command[0], command.slice(1), {
    stdio: ["inherit", "pipe", "pipe"],
    env: rpcEnv(url),
  });
  pipeRedacted(child.stdout, process.stdout, redact);
  pipeRedacted(child.stderr, process.stderr, redact);
  child.on("error", (error) => {
    console.error(redact(error.message));
    process.exitCode = 1;
  });
  child.on("exit", (code) => {
    process.exitCode = code ?? 1;
  });
}
