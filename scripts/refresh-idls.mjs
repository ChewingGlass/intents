// Fetches the IDL of each vendored program and updates it when its SHA-256 changed:
//
//     node scripts/refresh-idls.mjs [--root definitions] [--rpc https://api.mainnet-beta.solana.com]
//
// Each `definitions/<organization>/programs/<program>/source.json` names the origin of the
// program's IDL in `fetch`, and each `builder.source.json` names the origin of its builder's IDL:
//
// - `url`: a published file, written to `upstream.json`.
// - `account` and `layout`: an onchain IDL account, read over RPC and written to `upstream.json`.
//   The layout is `anchorIdl` or `programMetadata`.
// - `build`: our own program, whose IDL `cargo run -p intents-idl` writes to `programs/target/idl`.
//   It is copied to `builder.json`, or to `idl.json` for a `source.json`.
//
// `tree.upgrade` upgrades a Codama v1 tree, and `tree.importer` imports a legacy Anchor or Shank IDL.
// Both write `tree.json`. A `convert` step needs `anchor idl convert`, so the script only names the
// program. The script prints each program whose IDL changed. The fetched IDL is data: nothing runs it.

import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { parseArgs } from "node:util";
import { gunzipSync, inflateSync } from "node:zlib";

const { values } = parseArgs({
  options: {
    root: { type: "string", default: "definitions" },
    rpc: { type: "string", default: "https://api.mainnet-beta.solana.com" },
  },
});
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

const sources = readdirSync(values.root, { withFileTypes: true })
  .filter((organization) => organization.isDirectory())
  .map((organization) => join(values.root, organization.name, "programs"))
  .filter((programs) => existsSync(programs))
  .flatMap((programs) => readdirSync(programs).map((program) => join(programs, program)))
  .flatMap((folder) => ["source.json", "builder.source.json"].map((name) => join(folder, name)))
  .filter((path) => existsSync(path));

async function accountData(address) {
  const body = {
    jsonrpc: "2.0",
    id: 1,
    method: "getAccountInfo",
    params: [address, { encoding: "base64" }],
  };
  const response = await fetch(values.rpc, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const data = (await response.json()).result?.value?.data?.[0];
  if (!data) throw new Error(`${address}: no account`);
  return Buffer.from(data, "base64");
}

// Anchor: 8-byte discriminator, 32-byte authority, u32 length, then the zlib data.
// Program Metadata: the compression byte at 84, the u32 length at 87, and the data at 96.
function idlBytes(layout, data) {
  if (layout === "anchorIdl") return inflateSync(data.subarray(44, 44 + data.readUInt32LE(40)));
  if (layout !== "programMetadata") throw new Error(`unknown layout ${layout}`);

  const stored = data.subarray(96, 96 + data.readUInt32LE(87));
  const decompress = [(bytes) => bytes, gunzipSync, inflateSync][data[84]];
  if (!decompress) throw new Error(`unknown compression ${data[84]}`);
  return decompress(stored);
}

async function fetched(source) {
  if (source.fetch.url) {
    const response = await fetch(source.fetch.url);
    if (!response.ok) throw new Error(`${source.fetch.url}: HTTP ${response.status}`);
    return Buffer.from(await response.arrayBuffer());
  }

  if (source.fetch.account)
    return idlBytes(source.fetch.layout, await accountData(source.fetch.account));

  const crate = basename(source.fetch.build).replaceAll("-", "_");
  return readFileSync(join("programs/target/idl", `${crate}.json`));
}

async function tree(source, bytes) {
  if (source.tree.upgrade) {
    const { upgradeFromJson } = await import("@codama/upgrade");
    return upgradeFromJson(bytes.toString("utf8"));
  }

  const { rootNodeFromAnchor } = await import("@codama/nodes-from-anchor");
  const idl = JSON.parse(bytes.toString("utf8"));
  idl.name = idl.name?.replace(/[^A-Za-z0-9_]/g, "_");
  return rootNodeFromAnchor(idl);
}

const changed = [];

for (const path of sources) {
  const source = JSON.parse(readFileSync(path, "utf8"));
  const bytes = await fetched(source);
  if (sha256(bytes) === source.sha256) continue;

  const folder = path.slice(0, -basename(path).length);
  const target = path.endsWith("builder.source.json")
    ? "builder.json"
    : source.fetch.build
      ? "idl.json"
      : "upstream.json";
  writeFileSync(join(folder, target), bytes);
  source.sha256 = sha256(bytes);

  if (source.tree) {
    const text = `${JSON.stringify(await tree(source, bytes), null, 2)}\n`;
    writeFileSync(join(folder, "tree.json"), text);
    source.tree.sha256 = sha256(text);
  }

  writeFileSync(path, `${JSON.stringify(source, null, 2)}\n`);
  changed.push(source.convert ? `${folder} (run ${source.convert.tool} on upstream.json)` : folder);
}

for (const folder of changed) console.log(`changed: ${folder}`);
