// Deploys the hosted wallet and registry explorer in one command, in phases:
//
//     node scripts/host.mjs [--dry-run] [--dirty] [--skip <phases>] [--only <phases>]
//
// setup     creates what the project lacks: the APIs, the image repository, the runtime account
//           and the secrets. The runtime account has no project role and reads only its secrets.
// images    builds the service and Kora images at HEAD and pushes them to Artifact Registry
// secrets   copies the RPC and the relay keys from Doppler to Secret Manager, when they changed
// service   deploys `tooling/service/cloud-run.yaml` with the pushed digests to Cloud Run
// wallet    builds the wallet and deploys it with its `/api` function to Cloudflare Pages
// registry  builds the playground for devnet and deploys it with its functions to Cloudflare Pages
// check     calls the service and both origins, and fails when one does not answer
// smoke     runs the registry's browser smoke suite against the deployed registry origin. It runs
//           only when `--only` names it, because it needs a browser on the machine
//
// A lock file, `target/ship.lock`, shared with ship, lets one run work in a worktree at a time. A
// run fails when `HEAD` moves during it.
//
// Each run first refuses a GCP project or billing account that an organization holds, so no
// phase can reach an organization's resources. `--dry-run` reads and prints what each phase would
// change. `--dirty` lets a phase deploy a working tree with changes. The secrets phase runs under
// Doppler with the config `dev_cloud`. Logs go to `target/host/logs`.
//
// HOST_GCLOUD_CONFIG, HOST_GCP_PROJECT, HOST_GCP_REGION, HOST_WALLET_PROJECT, HOST_WALLET_ORIGIN,
// HOST_REGISTRY_PROJECT and HOST_REGISTRY_ORIGIN name other targets. DOPPLER_CONFIG and
// DOPPLER_SCOPE name another Doppler config and login.

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { checkOwnership, deployService, setup, syncSecrets } from "./host/cloud.mjs";
import { buildImages } from "./host/images.mjs";
import { check, deployRegistry, deployWallet, smokeRegistry } from "./host/pages.mjs";
import { CLUSTERS, resolveRpc } from "./rpc.mjs";
import { acquireLock } from "./ship/lock.mjs";
import { seconds } from "./ship/tasks.mjs";

const PHASES = ["setup", "images", "secrets", "service", "wallet", "registry", "check", "smoke"];
/// The phases that run only when `--only` names them.
const OPT_IN = new Set(["smoke"]);
const RUNNERS = {
  setup,
  images: buildImages,
  secrets: syncSecrets,
  service: deployService,
  wallet: deployWallet,
  registry: deployRegistry,
  check,
  smoke: smokeRegistry,
};

const { values: args } = parseArgs({
  options: {
    "dry-run": { type: "boolean" },
    dirty: { type: "boolean" },
    skip: { type: "string", default: "" },
    only: { type: "string", default: "" },
  },
});

function chosenPhases() {
  const list = (text) =>
    text
      .split(",")
      .map((phase) => phase.trim())
      .filter(Boolean);
  const named = [...list(args.skip), ...list(args.only)];
  const unknown = named.filter((phase) => !PHASES.includes(phase));
  if (unknown.length > 0)
    throw new Error(`unknown phases ${unknown.join(", ")}. The phases: ${PHASES.join(", ")}`);

  const only = list(args.only);
  return PHASES.filter(
    (phase) =>
      (only.length === 0 ? !OPT_IN.has(phase) : only.includes(phase)) &&
      !list(args.skip).includes(phase)
  );
}

/// `gcloud` from the PATH, else from the install folder of the Google Cloud CLI.
function gcloudBinary() {
  const installed = join(homedir(), "google-cloud-sdk/bin/gcloud");
  try {
    execFileSync("gcloud", ["--version"], { stdio: "ignore" });
    return "gcloud";
  } catch {
    if (existsSync(installed)) return installed;

    throw new Error("no gcloud on the PATH or in ~/google-cloud-sdk");
  }
}

/// HEAD and whether tracked files differ from it. An untracked file does not count. The images and
/// the Pages sites refuse changes without `--dirty`.
function revision(repo, phases) {
  const git = (gitArgs) => execFileSync("git", gitArgs, { cwd: repo, encoding: "utf8" }).trim();
  const commit = git(["rev-parse", "HEAD"]);
  const dirty = git(["status", "--porcelain", "--untracked-files=no"]) !== "";
  const deploysCode = ["images", "wallet", "registry"].some((phase) => phases.includes(phase));
  if (dirty && deploysCode && !args.dirty)
    throw new Error("the working tree has changes. Commit them, or pass --dirty.");

  return { commit, dirty, tag: `${commit.slice(0, 12)}${dirty ? "-dirty" : ""}` };
}

/// The values that the secrets phase copies. Each is removed from the environment, so no child
/// process gets it.
async function relaySecrets() {
  process.env.DOPPLER = "1";
  process.env.DOPPLER_CONFIG ??= "dev_cloud";
  process.env.DOPPLER_SCOPE ??= join(homedir(), ".config/intents-deploy");
  const rpc = await resolveRpc("devnet");
  if (rpc === CLUSTERS.devnet.publicRpc)
    throw new Error(`Doppler ${process.env.DOPPLER_CONFIG} holds no RPC_URL`);

  const { KORA_API_KEY: apiKey, KORA_FEE_PAYER_PRIVATE_KEY: feePayer } = process.env;
  if (!apiKey || !feePayer)
    throw new Error(
      `Doppler ${process.env.DOPPLER_CONFIG} needs KORA_API_KEY and KORA_FEE_PAYER_PRIVATE_KEY`
    );

  for (const name of [
    "RPC_URL",
    "RPC_KEY",
    "MAINNET_RPC_URL",
    "KORA_API_KEY",
    "KORA_FEE_PAYER_PRIVATE_KEY",
  ])
    delete process.env[name];

  return { "devnet-rpc": rpc, "kora-api-key": apiKey, "kora-fee-payer": feePayer };
}

async function main() {
  const phases = chosenPhases();
  const secrets = phases.includes("secrets") ? await relaySecrets() : undefined;

  const repo = new URL("..", import.meta.url).pathname.replace(/\/$/, "");
  const lock = acquireLock(repo, "host");
  const project = process.env.HOST_GCP_PROJECT ?? "bunker-chewing-glass";
  const region = process.env.HOST_GCP_REGION ?? "us-central1";
  const host = {
    repo,
    dryRun: args["dry-run"] ?? false,
    allowDirty: args.dirty ?? false,
    revision: revision(repo, phases),
    secrets,
    gcloud: gcloudBinary(),
    gcloudConfig: process.env.HOST_GCLOUD_CONFIG ?? "personal",
    project,
    region,
    registry: `${region}-docker.pkg.dev/${project}/intents`,
    runtimeAccount: `bunker-runtime@${project}.iam.gserviceaccount.com`,
    walletProject: process.env.HOST_WALLET_PROJECT ?? "bunker-wallet",
    walletOrigin: process.env.HOST_WALLET_ORIGIN ?? "https://bunker.chewing.glass",
    registryProject: process.env.HOST_REGISTRY_PROJECT ?? "intents-registry",
    registryOrigin: process.env.HOST_REGISTRY_ORIGIN ?? "https://registry.chewing.glass",
    state: join(repo, "target/host"),
    logs: join(repo, "target/host/logs"),
  };
  mkdirSync(host.logs, { recursive: true });

  checkOwnership(host);
  console.log(`host ${host.dryRun ? "--dry-run " : ""}${phases.join(", ")} to ${project}`);

  const times = [];
  const started = Date.now();
  for (const phase of phases) {
    console.log(`\n== ${phase}`);
    const phaseStarted = Date.now();
    try {
      await RUNNERS[phase](host);
    } finally {
      times.push(`${phase} ${seconds(Date.now() - phaseStarted)}`);
      console.log(`== ${phase} ${seconds(Date.now() - phaseStarted)}`);
    }
  }

  console.log(`\n${times.join(" · ")}\ntotal ${seconds(Date.now() - started)}`);
  lock.finish();
}

try {
  await main();
} catch (error) {
  console.error(`\nhost: ${error.message}`);
  process.exitCode = 1;
}
