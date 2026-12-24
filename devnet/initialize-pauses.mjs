// Creates the pause account of each Vector text verifier on devnet. The registry's definition pause
// authority is in its config, which `intents init-registry --pause-authority <address> --pause-admin <address>` names:
//
//     node devnet/initialize-pauses.mjs --dry-run [--doppler]
//     node devnet/initialize-pauses.mjs --keypair <authority> --pause-admin <address> [--pause-authority <address>] [--doppler]
//
// The keypair must be the upgrade authority of both verifiers, and it pays. The pause authority
// defaults to the keypair's address. Each account is created once, so the script skips it when it
// exists.
//
// The RPC comes from `scripts/rpc.mjs`.

import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the client by path.
import { base58, fromBase58 } from "../packages/intents-client/src/encoding.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the client by path.
import { rpcCall } from "../packages/intents-client/src/rpc.ts";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the PDA helper.
import { findProgramAddress } from "../programs/tools/anchor-idl.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";
import { keypairFile, meta, send } from "./transactions.mjs";

const { values: args } = parseArgs({
  options: {
    doppler: { type: "boolean" },
    "dry-run": { type: "boolean" },
    keypair: { type: "string" },
    "pause-authority": { type: "string" },
    "pause-admin": { type: "string" },
  },
});

// biome-ignore lint/security/noSecrets: The value is the upgradeable loader's public address.
const LOADER = "BPFLoaderUpgradeab1e11111111111111111111111";
const SYSTEM_PROGRAM = "11111111111111111111111111111111";
const VERIFIERS = [
  { name: "text_ed25519", program: "3ugByV8AwyDqogygjeoizisxANiNqexbnws2zBzSjjUM" },
  { name: "text_mldsa44", program: "AQyBAuaRS9XeuedCB4Eqj7ZJVij3sM58RFwow5boKUTa" },
];
const INITIALIZE_PAUSE = 0x80;

if (!args["dry-run"] && !args.keypair)
  throw new Error("--keypair <verifier upgrade authority> is required without --dry-run");
if (!args["dry-run"] && !args["pause-admin"])
  throw new Error("--pause-admin <address> is required without --dry-run");

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = (method, params) => rpcCall(url, method, params, (result) => result);

const pda = (seeds, program) => base58(findProgramAddress(seeds, fromBase58(program)));

const exists = async (address) =>
  (await rpc("getAccountInfo", [address, { encoding: "base64" }])).value !== null;

function addressBytes(address, flag) {
  const bytes = fromBase58(address);
  if (bytes.length !== 32 || base58(bytes) !== address)
    throw new Error(`${flag} must be a Solana address`);
  return bytes;
}

function initializePause(program, pause, payer, pauseAuthority, pauseAdmin) {
  return {
    program,
    accounts: [
      meta(payer, { signer: true, writable: true }),
      meta(payer, { signer: true }),
      meta(pda([fromBase58(program)], LOADER)),
      meta(pause, { writable: true }),
      meta(SYSTEM_PROGRAM),
    ],
    data: Buffer.concat([
      Buffer.from([INITIALIZE_PAUSE]),
      addressBytes(pauseAuthority, "--pause-authority"),
      addressBytes(pauseAdmin, "--pause-admin"),
    ]),
  };
}

try {
  const signer = args.keypair ? keypairFile(args.keypair) : undefined;
  const pauseAuthority = args["pause-authority"] ?? signer?.address ?? "(the keypair)";
  const pauseAdmin = args["pause-admin"] ?? "(--pause-admin)";
  const steps = VERIFIERS.map(({ name, program }) => {
    const address = pda([Buffer.from("pause")], program);

    return {
      name: `${name} pause`,
      address,
      build: (...keys) => initializePause(program, address, ...keys),
    };
  });

  for (const step of steps) {
    if (await exists(step.address)) {
      console.log(`${step.name} ${step.address} exists`);
      continue;
    }

    console.log(`${step.name} ${step.address}: create, pause authority ${pauseAuthority}, pause admin ${pauseAdmin}`);
    if (args["dry-run"] || signer === undefined) continue;

    const sent = await send(rpc, [signer], [step.build(signer.address, pauseAuthority, pauseAdmin)]);
    console.log(`  ${sent}`);
  }
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
