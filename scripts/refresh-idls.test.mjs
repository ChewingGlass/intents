import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";

import { check, githubFile, refresh } from "./refresh-idls.mjs";

const PROGRAM = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";
const PINNED = "a".repeat(40);
const MOVED = "b".repeat(40);
const OLD_IDL = `${JSON.stringify({ address: PROGRAM, instructions: [] })}\n`;
const NEW_IDL = `${JSON.stringify({ address: PROGRAM, instructions: [{ name: "buy_v3" }] })}\n`;
const OTHER_PROGRAM_IDL = JSON.stringify({ address: "11111111111111111111111111111111" });

const sha256 = (text) => createHash("sha256").update(text).digest("hex");
const rawUrl = (commit) =>
  `https://raw.githubusercontent.com/pump-fun/pump-public-docs/${commit}/idl/pump.json`;

/// The GitHub API and raw file server of one test: the branch head and the file at each commit.
const upstream = { head: PINNED, files: { [PINNED]: OLD_IDL }, requests: [] };
let server;
let origins;

before(async () => {
  server = createServer((request, response) => {
    upstream.requests.push(request.url);
    const url = new URL(request.url, "http://localhost");
    const raw = url.pathname.match(
      /^\/raw\/pump-fun\/pump-public-docs\/([0-9a-f]{40})\/idl\/pump\.json$/
    );
    const commits = url.pathname === "/repos/pump-fun/pump-public-docs/commits";
    const body = commits
      ? url.searchParams.get("path") === "idl/pump.json" && JSON.stringify([{ sha: upstream.head }])
      : raw && upstream.files[raw[1]];

    response.writeHead(body ? 200 : 404);
    response.end(body || "");
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));

  const local = `http://127.0.0.1:${server.address().port}`;
  origins = { rpc: `${local}/rpc`, githubApi: local, raw: `${local}/raw` };
});

after(() => server.close());

function vendoredTree(fetch, sha = sha256(OLD_IDL), kind = "fetched") {
  const root = mkdtempSync(join(tmpdir(), "refresh-idls-"));
  const folder = join(root, `acme.xyz/idls/${kind}/pump`);
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, "upstream.json"), OLD_IDL);
  writeFileSync(
    join(folder, "source.json"),
    `${JSON.stringify({ program: PROGRAM, format: "anchor", fetch, sha256: sha }, null, 2)}\n`
  );

  const source = () => JSON.parse(readFileSync(join(folder, "source.json"), "utf8"));
  const vendored = () => readFileSync(join(folder, "upstream.json"), "utf8");
  return { root, folder, source, vendored };
}

function upstreamAt(head, files) {
  upstream.head = head;
  upstream.files = files;
  upstream.requests = [];
}

test("a raw URL names its repository, commit and path", () => {
  assert.deepEqual(githubFile(rawUrl(PINNED)), {
    owner: "pump-fun",
    repository: "pump-public-docs",
    commit: PINNED,
    path: "idl/pump.json",
  });
  assert.throws(() => githubFile("https://example.com/idl.json"), /not a raw/);
});

test("a branch that did not move fetches no file", async () => {
  upstreamAt(PINNED, {});
  const tree = vendoredTree({ url: rawUrl(PINNED), branch: "main" });

  assert.deepEqual(await refresh(tree.root, origins), []);
  assert.equal(upstream.requests.length, 1);
});

test("a new source with no SHA-256 vendors the file at its commit", async () => {
  upstreamAt(PINNED, { [PINNED]: NEW_IDL });
  const tree = vendoredTree({ url: rawUrl(PINNED), branch: "main" }, "");

  const written = await refresh(tree.root, origins);

  assert.deepEqual(written, [join(tree.folder, "source.json"), join(tree.folder, "upstream.json")]);
  assert.equal(tree.source().sha256, sha256(NEW_IDL));
  assert.equal(tree.vendored(), NEW_IDL);
});

test("a new commit with other bytes moves the URL and the vendored copy", async () => {
  upstreamAt(MOVED, { [PINNED]: OLD_IDL, [MOVED]: NEW_IDL });
  const tree = vendoredTree({ url: rawUrl(PINNED), branch: "main" });

  const written = await refresh(tree.root, origins);

  assert.deepEqual(written, [join(tree.folder, "source.json"), join(tree.folder, "upstream.json")]);
  assert.deepEqual(tree.source().fetch, { url: rawUrl(MOVED), branch: "main" });
  assert.equal(tree.source().sha256, sha256(NEW_IDL));
  assert.equal(tree.vendored(), NEW_IDL);
});

test("a new commit with the same bytes changes nothing", async () => {
  upstreamAt(MOVED, { [MOVED]: OLD_IDL });
  const tree = vendoredTree({ url: rawUrl(PINNED), branch: "main" });

  assert.deepEqual(await refresh(tree.root, origins), []);
  assert.equal(tree.source().fetch.url, rawUrl(PINNED));
});

test("an upstream IDL of another program is refused", async () => {
  upstreamAt(MOVED, { [MOVED]: OTHER_PROGRAM_IDL });
  const tree = vendoredTree({ url: rawUrl(PINNED), branch: "main" });

  await assert.rejects(refresh(tree.root, origins), /names 11111111111111111111111111111111/);
  assert.equal(tree.vendored(), OLD_IDL);
});

test("a pinned file is checked at its commit", async () => {
  upstreamAt(MOVED, { [PINNED]: OLD_IDL });
  const pinned = { url: rawUrl(PINNED), pinned: "later commits describe another program" };

  assert.deepEqual(await refresh(vendoredTree(pinned).root, origins), []);
  assert.deepEqual(upstream.requests, [`/raw/pump-fun/pump-public-docs/${PINNED}/idl/pump.json`]);
  await assert.rejects(refresh(vendoredTree(pinned, sha256(NEW_IDL)).root, origins), /other bytes/);
});

test("a url source without a branch or a pin is refused", async () => {
  await assert.rejects(
    refresh(vendoredTree({ url: rawUrl(PINNED) }).root, origins),
    /branch or pinned/
  );
});

test("the check passes a vendored IDL and refuses a hand edit", () => {
  const tree = vendoredTree({ url: rawUrl(PINNED), branch: "main" });
  assert.deepEqual(check(tree.root), { checked: 1, problems: [] });

  writeFileSync(join(tree.folder, "upstream.json"), NEW_IDL);
  writeFileSync(join(tree.folder, "notes.json"), "{}");
  assert.deepEqual(check(tree.root).problems, [
    `${join(tree.folder, "upstream.json")}: not the SHA-256 that source.json records; run the refresh`,
    `${join(tree.folder, "notes.json")}: source.json names no such file`,
  ]);
});

test("the check refuses an origin in the folder of the other kind", () => {
  const built = vendoredTree({ url: rawUrl(PINNED), branch: "main" }, sha256(OLD_IDL), "built");
  const fetched = vendoredTree({ build: "programs/pump" });

  assert.deepEqual(check(built.root).problems, [
    `${join(built.folder, "source.json")}: a built folder holds no such origin`,
  ]);
  assert.match(check(fetched.root).problems[0], /a fetched folder holds no such origin/);
});
