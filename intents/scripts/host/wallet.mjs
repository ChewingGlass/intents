// The Cloudflare half of `scripts/host.mjs`: builds the wallet, deploys it to Pages with the
// service's origin, and checks both from outside. Wrangler uses its own login or
// `CLOUDFLARE_API_TOKEN`.

import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
// biome-ignore lint/style/noRestrictedImports: The host and ship scripts share the logged runner.
import { runLogged } from "../ship/tasks.mjs";
import { serviceUrl } from "./cloud.mjs";

/// The version that `.github/workflows/wallet-deploy.yml` pins.
const WRANGLER = ["npx", "--yes", "wrangler@4.168.0"];
const ATTEMPTS = 5;

function wrangler(host, args, { input } = {}) {
  const [binary, ...rest] = WRANGLER;
  return execFileSync(binary, [...rest, ...args], {
    cwd: join(host.repo, "apps/wallet"),
    encoding: "utf8",
    input,
    stdio: ["pipe", "pipe", "pipe"],
  });
}

async function build(host) {
  for (const [name, filter, script] of [
    ["verifier", "@sdp/intents-verifier", "build:wasm"],
    ["wallet", "bunker-wallet", "build"],
  ]) {
    const result = await runLogged({
      command: ["pnpm", "--filter", filter, script],
      cwd: host.repo,
      log: join(host.logs, `${name}.log`),
    });
    if (!result.ok) throw new Error(`the ${name} build failed. See ${result.log}`);
  }
}

export async function deployWallet(host) {
  const origin = serviceUrl(host);
  if (host.dryRun) {
    console.log(
      `  would build the wallet and deploy it to Pages ${host.pagesProject}, SERVICE_ORIGIN ${origin}`
    );
    return;
  }

  await build(host);

  if (!wrangler(host, ["pages", "project", "list"]).includes(host.pagesProject))
    wrangler(host, [
      "pages",
      "project",
      "create",
      host.pagesProject,
      "--production-branch",
      "main",
    ]);

  wrangler(
    host,
    ["pages", "secret", "put", "SERVICE_ORIGIN", "--project-name", host.pagesProject],
    {
      input: origin,
    }
  );

  const { commit, dirty } = host.revision;
  const output = wrangler(host, [
    "pages",
    "deploy",
    "dist",
    "--project-name",
    host.pagesProject,
    "--branch",
    "main",
    "--commit-hash",
    commit,
    ...(dirty ? ["--commit-dirty=true"] : []),
  ]);
  const deployment = output.match(/https:\/\/\S+\.pages\.dev/)?.[0];
  console.log(
    `  deployed ${commit.slice(0, 12)}${dirty ? " with changes" : ""} to ${deployment ?? host.pagesProject}`
  );
}

/// The status of `url` after at most `ATTEMPTS` tries. A new Pages deployment answers 522 from some
/// locations for its first minutes.
async function statusOf(url, accept) {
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

export async function check(host) {
  const service = serviceUrl(host);
  const listsRegistry = async (response) =>
    ((await response.json()).organizations ?? []).some((org) => org.name === "chewing.glass");
  const checks = [
    [`${service}/health`, async () => true],
    [
      `${host.walletOrigin}/`,
      async (response) => (await response.text()).includes('<div id="root"'),
    ],
    [`${host.walletOrigin}/api/v1/registry`, listsRegistry],
  ];

  const results = [];
  for (const [url, accept] of checks) results.push([url, await statusOf(url, accept)]);
  for (const [url, status] of results)
    console.log(
      `  ${status === "ok" ? "ok  " : "FAIL"} ${url}${status === "ok" ? "" : ` (${status})`}`
    );

  const failed = results.filter(([, status]) => status !== "ok");
  if (failed.length > 0) throw new Error(`${failed.length} of ${results.length} checks failed`);
}
