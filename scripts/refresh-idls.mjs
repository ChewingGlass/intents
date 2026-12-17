// Fetches the IDL of each vendored program and updates it when its SHA-256 changed:
//
//     node scripts/refresh-idls.mjs [--root definitions]
//
// Each `definitions/<organization>/programs/<program>/source.json` names its origin in `fetch`.
// Only a `url` origin is fetched; a `build` origin is our own program, which `anchor build` writes.
// A Codama v1 tree is upgraded with `@codama/upgrade` into `tree.json`, which the program file reads.
// The script prints each program whose IDL changed. The fetched IDL is data: nothing runs it.

import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({ options: { root: { type: "string", default: "definitions" } } });
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

const sources = readdirSync(values.root, { withFileTypes: true })
  .filter((organization) => organization.isDirectory())
  .map((organization) => join(values.root, organization.name, "programs"))
  .filter((programs) => existsSync(programs))
  .flatMap((programs) => readdirSync(programs).map((program) => join(programs, program, "source.json")))
  .filter((path) => existsSync(path));

const changed = [];

for (const path of sources) {
  const source = JSON.parse(readFileSync(path, "utf8"));
  if (!source.fetch?.url) continue;

  const response = await fetch(source.fetch.url);
  if (!response.ok) throw new Error(`${source.fetch.url}: HTTP ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  if (sha256(bytes) === source.sha256) continue;

  const folder = path.slice(0, -"source.json".length);
  writeFileSync(join(folder, "upstream.json"), bytes);
  source.sha256 = sha256(bytes);

  if (source.tree) {
    const { upgradeFromJson } = await import("@codama/upgrade");
    const tree = `${JSON.stringify(upgradeFromJson(bytes.toString("utf8")), null, 2)}\n`;
    writeFileSync(join(folder, "tree.json"), tree);
    source.tree.sha256 = sha256(tree);
  }

  writeFileSync(path, `${JSON.stringify(source, null, 2)}\n`);
  changed.push(folder);
}

for (const folder of changed) console.log(`changed: ${folder}`);
