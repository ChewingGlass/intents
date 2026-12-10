// Fetches the mainnet programs that the tests run in LiteSVM, and checks each against its pinned
// SHA-256 in `fixture-programs.json`. The binaries stay out of git, because they are the protocols'
// licensed programs. Each `file` in the JSON is relative to `programs`. From the repository root:
//
//   node programs/tools/fetch-programs.mjs [--doppler]
//
// The RPC comes from `resolveUpstream` in `scripts/rpc.mjs`: `MAINNET_RPC_URL` with `RPC_KEY`, read
// from Doppler with `--doppler`, else the public mainnet RPC. A file whose hash already matches is
// kept. A program that changed on mainnet fails the check, because the account fixtures were dumped
// against the pinned version. Dump the account fixtures again, then pin the new hash.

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

const { url, source } = await resolveUpstream();
const redact = redactor(url);
const rpc = rpcClient(url);
console.error(`RPC: ${source}.`);

let failed = false;
for (const { program, file, sha256: pinned } of missing) {
  const fetched = await fetchProgram(rpc, program).catch((error) => {
    throw new Error(redact(error.message));
  });
  const hash = sha256(fetched.binary);

  if (hash !== pinned) {
    console.error(
      `${file} (${program}) changed on mainnet at slot ${fetched.deploySlot}: pinned ${pinned}, now ${hash}`
    );
    failed = true;
    continue;
  }

  const path = fileURLToPath(new URL(`../${file}`, import.meta.url));
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, fetched.binary);
  console.log(`fetched ${file}`);
}

process.exit(failed ? 1 : 0);
