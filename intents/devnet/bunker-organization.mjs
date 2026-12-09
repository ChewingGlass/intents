// Creates the `bunker` registry organization, whose authority is the bunker program's upgrade
// authority. The admin intents (`set_owner`, `configure`, `widen_scope`, `narrow_scope`) publish
// under it:
//
//     node devnet/bunker-organization.mjs [--doppler] [--keypair <registry admin>]
//
// Without `--keypair`, the script prints the organization's address, the upgrade authority and the
// registry's state, and sends nothing. With it, the keypair creates and pays for the organization,
// so it must be the registry admin while the registry gates organizations. The script reads the
// authority from the chain, so the keypair cannot name another one. `check-bunkers.mjs` fails when
// the two keys differ. The RPC comes from `scripts/rpc.mjs`.

import { createHash, createPrivateKey, sign } from "node:crypto";
import { readFileSync } from "node:fs";
import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { base58, fromBase58, rpcClient } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the PDA helper.
import { findProgramAddress } from "../programs/tools/anchor-idl.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";
import {
  BUNKER_ORGANIZATION,
  discriminator,
  organizationAddress,
  organizationAuthority,
  REGISTRY_PROGRAM,
  upgradeAuthority,
} from "./bunker-accounts.mjs";

const { values: args } = parseArgs({
  options: {
    doppler: { type: "boolean" },
    keypair: { type: "string" },
  },
});

const SYSTEM_PROGRAM = "11111111111111111111111111111111";
const CREATE_ORGANIZATION = discriminator("global:create_organization");

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = rpcClient(url);

function shortVec(length) {
  const bytes = [];
  for (let rest = length; ; rest >>= 7) {
    if (rest < 0x80) return Buffer.from([...bytes, rest]);
    bytes.push((rest & 0x7f) | 0x80);
  }
}

/// The `create_organization` args: the name's SHA-256, the name with a `u32` length, then the
/// authority.
function createData(name, authority) {
  const bytes = Buffer.from(name);
  const length = Buffer.alloc(4);
  length.writeUInt32LE(bytes.length);

  return Buffer.concat([
    CREATE_ORGANIZATION,
    createHash("sha256").update(bytes).digest(),
    length,
    bytes,
    fromBase58(authority),
  ]);
}

/// A legacy message of one `create_organization` that `payer` pays and creates. Its keys are the
/// payer, the writable organization, then the config, the system program and the registry.
function message(payer, authority, blockhash) {
  const config = base58(findProgramAddress([Buffer.from("config")], fromBase58(REGISTRY_PROGRAM)));
  const organization = organizationAddress(BUNKER_ORGANIZATION);
  const readonly = [config, SYSTEM_PROGRAM, REGISTRY_PROGRAM];
  const keys = [payer, organization, ...readonly];
  const metas = [payer, payer, config, organization, SYSTEM_PROGRAM];
  const accounts = metas.map((key) => keys.indexOf(key));
  const data = createData(BUNKER_ORGANIZATION, authority);
  const instruction = Buffer.concat([
    Buffer.from([keys.indexOf(REGISTRY_PROGRAM)]),
    shortVec(accounts.length),
    Buffer.from(accounts),
    shortVec(data.length),
    data,
  ]);

  return Buffer.concat([
    Buffer.from([1, 0, readonly.length]),
    shortVec(keys.length),
    ...keys.map(fromBase58),
    fromBase58(blockhash),
    shortVec(1),
    instruction,
  ]);
}

/// The key from a Solana CLI keypair file: the 32-byte seed, then the public key.
function keypair(path) {
  const bytes = Buffer.from(JSON.parse(readFileSync(path, "utf8")));
  const pkcs8 = Buffer.concat([
    Buffer.from("302e020100300506032b657004220420", "hex"),
    bytes.subarray(0, 32),
  ]);

  return {
    address: base58(bytes.subarray(32, 64)),
    key: createPrivateKey({ key: pkcs8, format: "der", type: "pkcs8" }),
  };
}

async function send(signer, authority) {
  const { value } = await rpc("getLatestBlockhash", [{ commitment: "confirmed" }]);
  const unsigned = message(signer.address, authority, value.blockhash);
  const transaction = Buffer.concat([shortVec(1), sign(null, unsigned, signer.key), unsigned]);
  const sent = await rpc("sendTransaction", [
    transaction.toString("base64"),
    { encoding: "base64", preflightCommitment: "confirmed" },
  ]);

  for (let attempt = 0; attempt < 60; attempt += 1) {
    const [status] = (await rpc("getSignatureStatuses", [[sent]])).value;
    if (status?.err) throw new Error(`${sent} failed: ${JSON.stringify(status.err)}`);
    if (status?.confirmationStatus === "confirmed" || status?.confirmationStatus === "finalized")
      return sent;
    await new Promise((resolve) => setTimeout(resolve, 1000));
  }

  throw new Error(`${sent} did not confirm within a minute`);
}

try {
  const authority = await upgradeAuthority(rpc);
  const held = await organizationAuthority(rpc, BUNKER_ORGANIZATION);
  console.log(
    `organization ${BUNKER_ORGANIZATION} at ${organizationAddress(BUNKER_ORGANIZATION)}, upgrade authority ${authority}`
  );

  if (held !== undefined) {
    if (held !== authority) throw new Error(`the organization's authority is ${held}`);
    console.log("the registry holds the organization with the upgrade authority");
    process.exit(0);
  }

  if (!args.keypair) {
    console.log("the registry holds no such organization. --keypair <registry admin> creates it.");
    process.exit(0);
  }

  const sent = await send(keypair(args.keypair), authority);
  if ((await organizationAuthority(rpc, BUNKER_ORGANIZATION)) !== authority)
    throw new Error(`${sent} confirmed, but the organization does not hold the upgrade authority`);
  console.log(`created: ${sent}`);
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
