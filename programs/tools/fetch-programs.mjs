// Fetches the programs that the tests run in LiteSVM and checks each against its pinned SHA-256
// in `fixture-programs.json`. A fixture can name its upstream executable by URL.
// Each `file` in the JSON is relative to `programs`. From the repository root:
//
//   node programs/tools/fetch-programs.mjs [--doppler]
//
// The RPC comes from `resolveUpstream` in `scripts/rpc.mjs`: `MAINNET_RPC_URL` with `RPC_KEY`, read
// from Doppler with `--doppler`, else the public mainnet RPC. A file whose hash already matches is
// kept. A program that changed upstream fails the check and is not written, because the tests and
// the account fixtures follow the pinned version. The message says how to review and pin the change.

import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { base58, rpcClient } from "../../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveUpstream } from "../../scripts/rpc.mjs";

const PROGRAMS = JSON.parse(readFileSync(new URL("./fixture-programs.json", import.meta.url)));

/// A program data account holds a 45-byte header, then the ELF, then zeros. The header starts with
/// a 4-byte tag and the 8-byte slot of the last deploy.
const PROGRAM_DATA_HEADER = 45;
const DEPLOY_SLOT = 4;

const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

/// The ELF ends with its section headers.
function elf(bytes) {
  const sectionHeaders = Number(bytes.readBigUInt64LE(0x28));
  const sectionHeaderLen = bytes.readUInt16LE(0x3a);
  const sectionHeaderCount = bytes.readUInt16LE(0x3c);

  return bytes.subarray(0, sectionHeaders + sectionHeaderLen * sectionHeaderCount);
}

async function fetchProgram(rpc, program) {
  const account = async (address) => {
    const result = await rpc("getAccountInfo", [address, { encoding: "base64" }]);
    if (!result?.value) throw new Error(`cannot read ${address}: no account`);

    return Buffer.from(result.value.data[0], "base64");
  };

  const programAccount = await account(program);
  const programData = await account(base58(programAccount.subarray(4, 36)));

  return {
    binary: elf(programData.subarray(PROGRAM_DATA_HEADER)),
    deploySlot: programData.readBigUInt64LE(DEPLOY_SLOT),
  };
}

const missing = PROGRAMS.filter(({ file, sha256: pinned }) => {
  const path = new URL(`../${file}`, import.meta.url);
  return !existsSync(path) || sha256(readFileSync(path)) !== pinned;
});
if (missing.length === 0) process.exit(0);

async function fetchFromUpstream(fixtures) {
  const { url, source } = await resolveUpstream();
  const redact = redactor(url);
  const rpc = rpcClient(url);
  console.error(`RPC: ${source}.`);

  for (const fixture of fixtures) {
    const fetched = await fetchProgram(rpc, fixture.program).catch((error) => {
      throw new Error(redact(error.message));
    });
    writeFixture(fixture, fetched.binary, {
      change: `changed on mainnet. Its last deploy is at slot ${fetched.deploySlot}`,
      review: `its release notes and https://verify.osec.io/status/${fixture.program}`,
    });
  }
}

let failed = false;
function writeFixture({ program, file, sha256: pinned }, binary, upstream) {
  const hash = sha256(binary);

  if (hash !== pinned) {
    console.error(
      [
        `The program ${program} of ${file} ${upstream.change}.`,
        `  pinned:  ${pinned}`,
        `  fetched: ${hash}`,
        "The tests run only against the pinned program, so the file is not written.",
        `1. Review the upstream change, such as ${upstream.review}.`,
        `2. Set the sha256 of ${file} in programs/tools/fixture-programs.json to the fetched hash.`,
        "3. Run this script again, then the tests that load the program.",
        "   Dump the account fixtures again if the program changed an account layout.",
        "",
      ].join("\n")
    );
    failed = true;
    return;
  }

  const path = fileURLToPath(new URL(`../${file}`, import.meta.url));
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, binary);
  console.log(`fetched ${file}`);
}

for (const fixture of missing.filter(({ url }) => url)) {
  const response = await fetch(fixture.url);
  if (!response.ok) throw new Error(`cannot fetch ${fixture.file}: HTTP ${response.status}`);
  writeFixture(fixture, Buffer.from(await response.arrayBuffer()), {
    change: `changed at ${fixture.url}`,
    review: "the commit history of that file",
  });
}

const mainnet = missing.filter(({ url }) => !url);
if (mainnet.length > 0) await fetchFromUpstream(mainnet);

process.exit(failed ? 1 : 0);
