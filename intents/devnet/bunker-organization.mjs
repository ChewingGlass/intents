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

import { createHash } from "node:crypto";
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
import { keypairFile, meta, send } from "./transactions.mjs";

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

/// One `create_organization` that `payer` pays and creates.
function createOrganization(payer, authority) {
  const config = base58(findProgramAddress([Buffer.from("config")], fromBase58(REGISTRY_PROGRAM)));
  const accounts = [
    meta(payer, { signer: true, writable: true }),
    meta(payer, { signer: true }),
    meta(config),
    meta(organizationAddress(BUNKER_ORGANIZATION), { writable: true }),
    meta(SYSTEM_PROGRAM),
  ];

  return { program: REGISTRY_PROGRAM, accounts, data: createData(BUNKER_ORGANIZATION, authority) };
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

  const signer = keypairFile(args.keypair);
  const sent = await send(rpc, [signer], [createOrganization(signer.address, authority)]);
  if ((await organizationAuthority(rpc, BUNKER_ORGANIZATION)) !== authority)
    throw new Error(`${sent} confirmed, but the organization does not hold the upgrade authority`);
  console.log(`created: ${sent}`);
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
