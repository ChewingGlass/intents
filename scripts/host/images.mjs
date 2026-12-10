// The images phase of `scripts/host.mjs`: builds the service and Kora images at HEAD, pushes them,
// and writes their digests to `target/host/images.json` for the service phase.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
// biome-ignore lint/style/noRestrictedImports: The host and ship scripts share the logged runner.
import { runLogged } from "../ship/tasks.mjs";
import { gcloud } from "./cloud.mjs";

const CONTAINER = process.env.HOST_CONTAINER ?? "podman";

/// The image name and the Dockerfile of each image, relative to the repository root, its build
/// context.
const IMAGES = {
  service: { name: "sdp-intents-service", dockerfile: "crates/service/Dockerfile" },
  kora: { name: "intents-kora", dockerfile: "devnet/kora.Dockerfile" },
};

async function run(host, name, command) {
  const result = await runLogged({
    command,
    cwd: host.repo,
    log: join(host.logs, `${name}.log`),
  });
  if (!result.ok) throw new Error(`${name} failed. See ${result.log}`);

  return result;
}

/// Builds and pushes one image, and returns its reference by digest.
async function buildAndPush(host, key, tag) {
  const { name, dockerfile } = IMAGES[key];
  const image = `${host.registry}/${name}:${tag}`;
  await run(host, `build-${key}`, [CONTAINER, "build", "-f", dockerfile, "-t", image, "."]);

  const digestFile = join(host.logs, `${key}.digest`);
  await run(host, `push-${key}`, [CONTAINER, "push", "--digestfile", digestFile, image]);
  const digest = readFileSync(digestFile, "utf8").trim();
  if (!/^sha256:[0-9a-f]{64}$/.test(digest)) throw new Error(`${digestFile} holds no digest`);

  return `${host.registry}/${name}@${digest}`;
}

export async function buildImages(host) {
  const { commit, dirty, tag } = host.revision;
  if (host.dryRun) {
    for (const { name, dockerfile } of Object.values(IMAGES))
      console.log(`  would build ${dockerfile} and push ${host.registry}/${name}:${tag}`);
    return;
  }

  const token = gcloud(host, ["auth", "print-access-token"]);
  execFileSync(
    CONTAINER,
    ["login", "-u", "oauth2accesstoken", "--password-stdin", host.registry.split("/")[0]],
    { input: token, stdio: ["pipe", "ignore", "inherit"] }
  );

  const [service, kora] = await Promise.all([
    buildAndPush(host, "service", tag),
    buildAndPush(host, "kora", tag),
  ]);
  const images = { revision: commit, dirty, service, kora };
  writeFileSync(join(host.state, "images.json"), `${JSON.stringify(images, null, 2)}\n`);
  console.log(`  service ${service}\n  kora    ${kora}`);
}
