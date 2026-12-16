// Places the Vector programs on a local surfnet and starts each verifier's pause account:
//
//   node e2e/vector-programs.mjs [rpc]
//
// The Vector core goes in only when the fork has no executable at its mainnet address. The
// verifiers and the scope guard come from `programs/target/deploy`, built without the `devnet`
// feature, so a verifier names the cluster `localnet`. This is for a local surfnet only.

import { existsSync, mkdirSync, readFileSync } from "node:fs";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the transaction sender.
import { keypairFile, meta, send } from "../devnet/transactions.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the PDA helper.
import { findProgramAddress } from "../programs/tools/anchor-idl.mjs";
import { SYSTEM, base58, fromBase58, keypair, rpcClient } from "./surfnet.mjs";

const DEPLOY = new URL("../programs/target/deploy/", import.meta.url);
const LOADER = "BPFLoaderUpgradeab1e11111111111111111111111";
const VECTOR_CORE = "vectorcLBXJ2TuoKuUygkEi6FWqvBnbHDEDWoYamfjV";
const ED25519_VERIFIER = "3ugByV8AwyDqogygjeoizisxANiNqexbnws2zBzSjjUM";
const ML_DSA_44_VERIFIER = "AQyBAuaRS9XeuedCB4Eqj7ZJVij3sM58RFwow5boKUTa";
const SCOPE_GUARD = "3tjNFiqSj6MxhKw7vPn8hxkj6z5y4R2VvrfTNpMi42Tm";
const INITIALIZE_PAUSE = 0x80;

/// Writes the executable at `path` to `address` as an upgradeable program. The cheatcode refuses
/// an address that holds a plain account, such as lamports sent to the program's address, so the
/// address first takes the header of a program account that names its program data.
async function place(rpc, address, path, name) {
  if (!existsSync(path)) throw new Error(`${name} is not built. Run \`just build-programs\`.`);

  const held = (await rpc("getAccountInfo", [address, { encoding: "base64" }])).value;
  if (held && !held.executable) {
    const programData = findProgramAddress([fromBase58(address)], fromBase58(LOADER));
    const data = Buffer.concat([Buffer.from([2, 0, 0, 0]), programData]).toString("hex");
    await rpc("surfnet_setAccount", [address, { lamports: held.lamports, owner: LOADER, executable: true, data }]);
  }

  await rpc("surfnet_writeProgram", [address, readFileSync(path).toString("hex"), 0]);
  console.log(`placed ${name} at ${address}`);
}

/// The verifier's pause account, created by the verifier's upgrade authority, which holds both
/// pause roles. Every Vector execute reads it.
async function initializePause(rpc, authority, verifier) {
  await rpc("surfnet_setProgramAuthority", [verifier, authority.address]);

  const pause = base58(findProgramAddress([Buffer.from("pause")], fromBase58(verifier)));
  if ((await rpc("getAccountInfo", [pause, { encoding: "base64" }])).value !== null) return;

  const programData = base58(findProgramAddress([fromBase58(verifier)], fromBase58(LOADER)));
  const key = fromBase58(authority.address);
  await send(rpc, [authority], [{
    program: verifier,
    accounts: [
      meta(authority.address, { signer: true, writable: true }),
      meta(authority.address, { signer: true }),
      meta(programData),
      meta(pause, { writable: true }),
      meta(SYSTEM),
    ],
    data: Buffer.concat([Buffer.from([INITIALIZE_PAUSE]), key, key]),
  }]);
  console.log(`the pause ${pause} of ${verifier} exists`);
}

export async function placeVectorPrograms(rpc, authority) {
  const core = (await rpc("getAccountInfo", [VECTOR_CORE, { encoding: "base64" }])).value;

  if (core?.executable) {
    console.log(`the fork holds the Vector core at ${VECTOR_CORE}`);
  } else {
    const fixture = new URL("../programs/core/text-ed25519/fixtures/vector.so", import.meta.url);
    await place(rpc, VECTOR_CORE, fixture, "the Vector core");
  }

  await place(rpc, ED25519_VERIFIER, new URL("text_ed25519.so", DEPLOY), "text_ed25519");
  await place(rpc, ML_DSA_44_VERIFIER, new URL("text_mldsa44.so", DEPLOY), "text_mldsa44");
  await place(rpc, SCOPE_GUARD, new URL("scope_guard.so", DEPLOY), "scope_guard");
  await rpc("surfnet_setAccount", [authority.address, { lamports: 10_000_000_000 }]);

  for (const verifier of [ED25519_VERIFIER, ML_DSA_44_VERIFIER]) {
    await initializePause(rpc, authority, verifier);
  }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const folder = `${process.env.E2E_OUT ?? new URL("../target/vector-e2e", import.meta.url).pathname}/wallets/`;
  mkdirSync(folder, { recursive: true });

  const authority = keypairFile(keypair(folder, "vector-authority", { keep: true }).path);
  await placeVectorPrograms(rpcClient(process.argv[2] ?? "http://127.0.0.1:8899"), authority);
}
