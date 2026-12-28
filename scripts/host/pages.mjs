// The Cloudflare half of `scripts/host.mjs`: builds the wallet and the registry explorer,
// deploys each to its Pages project with the service's origin, and checks both from outside.
// Wrangler uses its own login or `CLOUDFLARE_API_TOKEN`.

import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
// biome-ignore lint/style/noRestrictedImports: The host and ship scripts share the devnet settings.
import { localConfig } from "../../devnet/local-config.mjs";
// biome-ignore lint/style/noRestrictedImports: The host and ship scripts share the logged runner.
import { runLogged } from "../ship/tasks.mjs";
// biome-ignore lint/style/noRestrictedImports: The host and ship scripts share the cluster settings.
import { serviceUrl } from "./cloud.mjs";

/// The version that `.github/workflows/wallet-deploy.yml` pins.
const WRANGLER = ["npx", "--yes", "wrangler@4.168.0"];
const PUBLIC_DEVNET = "https://api.devnet.solana.com";
const ATTEMPTS = 5;

/// Each Pages site: its app folder, its pnpm package, its project, its build variables, and whether
/// its build needs the verifier module.
function sites(host) {
  return {
    wallet: {
      app: "apps/wallet",
      pkg: "intents-wallet",
      project: host.walletProject,
      env: { VITE_REGISTRY_URL: host.registryOrigin },
      verifier: true,
    },
    registry: {
      app: "apps/intents-playground",
      pkg: "intents-playground",
      project: host.registryProject,
      env: {
        VITE_PLAYGROUND_SERVICE: `${host.registryOrigin}/api`,
        VITE_PLAYGROUND_RPC: PUBLIC_DEVNET,
        VITE_PLAYGROUND_PAGE_RPC: PUBLIC_DEVNET,
      },
      verifier: true,
    },
  };
}

function wrangler(host, site, args, { input } = {}) {
  const [binary, ...rest] = WRANGLER;
  return execFileSync(binary, [...rest, ...args], {
    cwd: join(host.repo, site.app),
    encoding: "utf8",
    input,
    stdio: ["pipe", "pipe", "pipe"],
  });
}

async function build(host, name, site) {
  for (const [step, pkg, script, env] of [
    ...(site.verifier ? [["verifier", "@intents/verifier", "build:wasm", {}]] : []),
    [name, site.pkg, "build", site.env],
  ]) {
    const result = await runLogged({
      command: ["pnpm", "--filter", pkg, script],
      cwd: host.repo,
      env: { ...process.env, ...env },
      log: join(host.logs, `${step}.log`),
    });
    if (!result.ok) throw new Error(`the ${step} build failed. See ${result.log}`);
  }
}

async function deploySite(host, name) {
  const site = sites(host)[name];
  const origin = serviceUrl(host);
  if (host.dryRun) {
    console.log(`  would build ${site.app} and deploy it to Pages ${site.project}`);
    console.log(`  SERVICE_ORIGIN ${origin}, ${JSON.stringify(site.env)}`);
    return;
  }

  await build(host, name, site);

  if (!wrangler(host, site, ["pages", "project", "list"]).includes(site.project))
    wrangler(host, site, [
      "pages",
      "project",
      "create",
      site.project,
      "--production-branch",
      "main",
    ]);

  wrangler(
    host,
    site,
    ["pages", "secret", "put", "SERVICE_ORIGIN", "--project-name", site.project],
    {
      input: origin,
    }
  );

  const { commit, dirty } = host.revision;
  const output = wrangler(host, site, [
    "pages",
    "deploy",
    "dist",
    "--project-name",
    site.project,
    "--branch",
    "main",
    "--commit-hash",
    commit,
    ...(dirty ? ["--commit-dirty=true"] : []),
  ]);
  const deployment = output.match(/https:\/\/\S+\.pages\.dev/)?.[0];
  console.log(
    `  deployed ${commit.slice(0, 12)}${dirty ? " with changes" : ""} to ${deployment ?? site.project}`
  );
}

export const deployWallet = (host) => deploySite(host, "wallet");
export const deployRegistry = (host) => deploySite(host, "registry");

/// The status of a request after at most `ATTEMPTS` tries. A new Pages deployment answers 522 from
/// some locations for its first minutes.
async function statusOf({ url, accept }) {
  let last = "no answer";
  for (let attempt = 0; attempt < ATTEMPTS; attempt++) {
    try {
      const response = await fetch(url, { signal: AbortSignal.timeout(15_000) });
      if (response.ok && (await accept(response))) return "ok";

      last = `${response.status}`;
    } catch (error) {
      last = error.cause?.code ?? error.message;
    }

    await sleep(2000);
  }

  return last;
}

/// Runs the registry's smoke suite against the deployed origin. The suite only reads, so it needs
/// no secret. The browser takes the libraries that `devnet/.env.local` names, as ship's does.
export async function smokeRegistry(host) {
  const command = ["pnpm", "-C", join(host.repo, "apps/intents-playground"), "smoke"];
  if (host.dryRun) {
    console.log(`  would run ${command.join(" ")} against ${host.registryOrigin}`);
    return;
  }

  const result = await runLogged({
    command,
    cwd: host.repo,
    env: { ...process.env, ...localConfig().smokeEnv, REGISTRY_SMOKE_URL: host.registryOrigin },
    log: join(host.logs, "smoke.log"),
  });
  const totals = result.output
    .split("\n")
    .filter((line) => /^\s+\d+ (passed|failed|skipped)/.test(line));
  for (const line of totals) console.log(`  ${line.trim()}`);
  if (!result.ok) throw new Error(`the registry smoke suite failed. See ${result.log}`);
}

export async function check(host) {
  const service = serviceUrl(host);
  const servesPage = async (response) => (await response.text()).includes('<div id="root"');
  const listsRegistry = async (response) =>
    ((await response.json()).organizations ?? []).some((org) => org.name === "chewing.glass");
  const checks = [
    { url: `${service}/health`, accept: async () => true },
    { url: `${host.walletOrigin}/`, accept: servesPage },
    { url: `${host.walletOrigin}/api/v1/registry`, accept: listsRegistry },
    { url: `${host.registryOrigin}/`, accept: servesPage },
    { url: `${host.registryOrigin}/api/v1/registry`, accept: listsRegistry },
  ];

  const results = [];
  for (const request of checks) results.push([request.url, await statusOf(request)]);
  for (const [url, status] of results)
    console.log(
      `  ${status === "ok" ? "ok  " : "FAIL"} ${url}${status === "ok" ? "" : ` (${status})`}`
    );

  const failed = results.filter(([, status]) => status !== "ok");
  if (failed.length > 0) throw new Error(`${failed.length} of ${results.length} checks failed`);
}
