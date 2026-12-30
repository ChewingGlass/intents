// Fetches the IDL of each vendored program and updates it when its SHA-256 changed:
//
//     node scripts/refresh-idls.mjs [--root definitions] [--rpc <url>] [--built] [--compile]
//     node scripts/refresh-idls.mjs --check [--root definitions]
//
// Each `definitions/<organization>/idls/fetched/<idl>/source.json` names the origin of an IDL
// from outside this repository, and each `idls/built/<idl>/source.json` names a program of this
// repository. `fetch` holds the origin:
//
// - `url` and `branch`: a file at a commit of a GitHub repository, written to `upstream.json`. The
//   script reads the last commit on `branch` that changed the file. When the file at that commit
//   has other bytes, `url` moves to that commit.
// - `url` and `pinned`: a file that stays at its commit. `pinned` says why. The script checks the
//   SHA-256.
// - `account` and `layout`: an onchain IDL account, read over RPC and written to `upstream.json`.
//   The layout is `anchorIdl` or `programMetadata`.
// - `build`: our own program, whose IDL `cargo run -p intents-idl` writes to `programs/target/idl`.
//   It is copied to `idl.json`. Only a folder of `idls/built` holds a `build` source.
//
// A new `source.json` states `"sha256": ""`, and the refresh vendors its file.
//
// `tree.upgrade` upgrades a Codama v1 tree, and `tree.importer` imports a legacy Anchor or Shank IDL.
// Both write `tree.json`, with the Codama packages that the root `package.json` pins. A `convert` step needs `anchor idl convert`, so the script only names the
// program. The script prints each file that it wrote. With `--compile`, it then runs
// `intents compile` and `intents compile --check`, which fail with the resolver's refusal when a
// program file no longer resolves. The fetched IDL is data: nothing runs it. `--built` refreshes only
// the folders of `idls/built`, which read no network. The script writes no file until every source
// is read, so a failed source leaves the tree as it was.
//
// `--check` reads nothing from the network and writes nothing. It fails when a file of an IDL
// folder does not have the SHA-256 that its `source.json` records, which a hand edit causes, or
// when a folder holds a file or an origin that does not belong there.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { gunzipSync, inflateSync } from "node:zlib";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the client by path.
import { rpcCall } from "../packages/intents-client/src/rpc.ts";

const RAW_ORIGIN = "https://raw.githubusercontent.com";

/// The origins that a refresh reads. Tests replace the GitHub origins with a local server.
export const ORIGINS = {
  rpc: "https://api.mainnet-beta.solana.com",
  githubApi: "https://api.github.com",
  raw: RAW_ORIGIN,
};

const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

/// The folders of `idls` that hold each kind of origin.
const FOLDERS = { fetched: (fetch) => !fetch.build, built: (fetch) => Boolean(fetch.build) };

const subfolders = (folder) =>
  existsSync(folder)
    ? readdirSync(folder, { withFileTypes: true })
        .filter((entry) => entry.isDirectory())
        .map((entry) => join(folder, entry.name))
        .sort()
    : [];

/// Each `source.json` of an IDL folder under `root`, with the kind of its folder.
function sources(root) {
  return subfolders(root).flatMap((organization) =>
    Object.keys(FOLDERS).flatMap((kind) =>
      subfolders(join(organization, "idls", kind)).map((folder) => ({ kind, path: join(folder, "source.json") }))
    )
  );
}

/// The repository, commit and path of a `raw.githubusercontent.com` URL.
export function githubFile(url) {
  const pattern = /^https:\/\/raw\.githubusercontent\.com\/([^/]+)\/([^/]+)\/([0-9a-f]{40})\/(.+)$/;
  const match = url.match(pattern);
  if (!match) throw new Error(`${url}: not a raw.githubusercontent.com URL at a commit`);

  const [, owner, repository, commit, path] = match;
  return { owner, repository, commit, path };
}

const rawUrl = (origin, file, commit) =>
  `${origin}/${file.owner}/${file.repository}/${commit}/${file.path}`;

async function fetchBytes(url, headers = {}) {
  const response = await fetch(url, { headers });
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  return Buffer.from(await response.arrayBuffer());
}

/// The last commit on `branch` that changed the file.
async function lastCommit(origins, file, branch) {
  const query = new URLSearchParams({ sha: branch, path: file.path, per_page: "1" });
  const url = `${origins.githubApi}/repos/${file.owner}/${file.repository}/commits?${query}`;
  const token = process.env.GITHUB_TOKEN;
  const headers = token ? { authorization: `Bearer ${token}` } : {};
  const [commit] = JSON.parse((await fetchBytes(url, headers)).toString("utf8"));
  if (!commit?.sha) throw new Error(`${url}: no commit on ${branch} changes ${file.path}`);

  return commit.sha;
}

/// The address that an IDL names, in the Codama, Anchor, or legacy Anchor and Shank form.
function idlProgram(bytes) {
  const idl = JSON.parse(bytes.toString("utf8"));
  return idl.program?.publicKey ?? idl.address ?? idl.metadata?.address;
}

async function accountData(origins, address) {
  const result = await rpcCall(origins.rpc, "getAccountInfo", [address, { encoding: "base64" }], (answer) => answer);
  const data = result?.value?.data?.[0];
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

/// The file of a `url` source at the commit to vendor, or `undefined` when the branch did not move.
async function published(origins, path, source) {
  const file = githubFile(source.fetch.url);

  if (source.fetch.pinned) {
    const bytes = await fetchBytes(rawUrl(origins.raw, file, file.commit));
    if (source.sha256 && sha256(bytes) !== source.sha256)
      throw new Error(`${path}: the file at pinned commit ${file.commit} has other bytes`);

    return { bytes, url: source.fetch.url };
  }

  if (!source.fetch.branch) throw new Error(`${path}: a url source names a branch or pinned`);

  // A new source records no SHA-256 yet, so it vendors the file even when the branch did not move.
  const commit = await lastCommit(origins, file, source.fetch.branch);
  if (commit === file.commit && source.sha256) return undefined;

  const bytes = await fetchBytes(rawUrl(origins.raw, file, commit));
  const named = idlProgram(bytes);
  if (named !== source.program)
    throw new Error(`${path}: the IDL at ${commit} names ${named}, not ${source.program}`);

  return { bytes, url: rawUrl(RAW_ORIGIN, file, commit) };
}

/// The bytes to vendor, and for a `url` source the URL that names them.
async function fetched(origins, path, source) {
  if (source.fetch.url) return published(origins, path, source);

  if (source.fetch.account)
    return {
      bytes: idlBytes(source.fetch.layout, await accountData(origins, source.fetch.account)),
    };

  const crate = basename(source.fetch.build).replaceAll("-", "_");
  return { bytes: readFileSync(join("programs/target/idl", `${crate}.json`)) };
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

const vendoredName = (source) => (source.fetch.build ? "idl.json" : "upstream.json");

/// Each file of an IDL folder, with the SHA-256 that its `source.json` records for it.
const recordedFiles = (source) => [
  { name: vendoredName(source), sha256: source.sha256 },
  ...(source.tree ? [{ name: "tree.json", sha256: source.tree.sha256 }] : []),
  ...(source.convert ? [{ name: "idl.json", sha256: source.convert.sha256 }] : []),
];

/// The problems of one IDL folder: a missing `source.json`, an origin of the other kind, a file
/// with another SHA-256 than its record, or a file with no record.
function folderProblems({ kind, path }) {
  if (!existsSync(path)) return [`${path}: missing`];

  const source = JSON.parse(readFileSync(path, "utf8"));
  const folder = dirname(path);
  const recorded = recordedFiles(source);
  const known = new Set(["source.json", ...recorded.map(({ name }) => name)]);
  const origin = FOLDERS[kind](source.fetch) ? [] : [`${path}: a ${kind} folder holds no such origin`];
  const changed = recorded
    .filter(({ name, sha256: recordedSha }) => {
      const file = join(folder, name);
      return !existsSync(file) || sha256(readFileSync(file)) !== recordedSha;
    })
    .map(({ name }) => `${join(folder, name)}: not the SHA-256 that source.json records; run the refresh`);
  const unknown = readdirSync(folder)
    .filter((name) => !known.has(name))
    .map((name) => `${join(folder, name)}: source.json names no such file`);

  return [...origin, ...changed, ...unknown];
}

/// The problems of every IDL folder under `root`, and the number of folders that it read.
export function check(root) {
  const found = sources(root);
  return { checked: found.length, problems: found.flatMap(folderProblems) };
}

/// The files of a changed IDL, its tree and its source file, each as a path and its contents.
async function refreshedFiles(origins, path) {
  const source = JSON.parse(readFileSync(path, "utf8"));
  const found = await fetched(origins, path, source);
  if (!found || sha256(found.bytes) === source.sha256) return [];

  const folder = dirname(path);
  source.sha256 = sha256(found.bytes);
  if (found.url) source.fetch.url = found.url;

  const vendored = { path: join(folder, vendoredName(source)), contents: found.bytes };
  const trees = [];
  if (source.tree) {
    const text = `${JSON.stringify(await tree(source, found.bytes), null, 2)}\n`;
    trees.push({ path: join(folder, "tree.json"), contents: text });
    source.tree.sha256 = sha256(text);
  }

  if (source.convert) console.log(`${folder}: run ${source.convert.tool} on upstream.json`);

  return [{ path, contents: `${JSON.stringify(source, null, 2)}\n` }, vendored, ...trees];
}

/// Refreshes each source under `root`, of every kind or only `kind`, and returns the paths that it
/// wrote.
export async function refresh(root, origins = ORIGINS, kind = undefined) {
  const changed = [];
  for (const { path } of sources(root).filter((source) => kind === undefined || source.kind === kind))
    changed.push(...(await refreshedFiles(origins, path)));

  for (const { path, contents } of changed) writeFileSync(path, contents);
  return changed.map(({ path }) => path);
}

function compile() {
  const cli = ["run", "-q", "--locked", "-p", "intents-cli", "--"];
  execFileSync("cargo", [...cli, "compile"], { stdio: "inherit" });
  execFileSync("cargo", [...cli, "compile", "--check"], { stdio: "inherit" });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({
    options: {
      root: { type: "string", default: "definitions" },
      rpc: { type: "string", default: ORIGINS.rpc },
      compile: { type: "boolean", default: false },
      check: { type: "boolean", default: false },
      built: { type: "boolean", default: false },
    },
  });

  if (values.check) {
    const { checked, problems } = check(values.root);
    for (const problem of problems) console.error(problem);
    console.log(`checked ${checked} IDL folders: ${problems.length} problems`);
    process.exit(problems.length === 0 ? 0 : 1);
  }

  const kind = values.built ? "built" : undefined;
  const written = await refresh(values.root, { ...ORIGINS, rpc: values.rpc }, kind);
  for (const path of written) console.log(`changed: ${path}`);
  if (values.compile && written.length > 0) compile();
}
