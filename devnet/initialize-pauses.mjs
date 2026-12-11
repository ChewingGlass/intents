// Creates the bunker program's pause and names the registry's definition pause authority on devnet:
//
//     node devnet/initialize-pauses.mjs --dry-run [--doppler]
//     node devnet/initialize-pauses.mjs --keypair <authority> [--pause-authority <address>] [--doppler]
//
// The keypair must be the bunker program's upgrade authority and the registry admin, and it pays.
// The pause authority defaults to the keypair's address. Each account is created once, so the
// script skips one that exists.
//
// The RPC comes from `scripts/rpc.mjs`.

import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC client.
import { base58, fromBase58, rpcClient } from "../e2e/surfnet.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the PDA helper.
import { findProgramAddress } from "../programs/tools/anchor-idl.mjs";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";
import { BUNKER_PROGRAM, discriminator, REGISTRY_PROGRAM } from "./bunker-accounts.mjs";
import { keypairFile, meta, send } from "./transactions.mjs";

const { values: args } = parseArgs({
  options: {
    doppler: { type: "boolean" },
    "dry-run": { type: "boolean" },
    keypair: { type: "string" },
    "pause-authority": { type: "string" },
  },
});

// biome-ignore lint/security/noSecrets: The value is the upgradeable loader's public address.
const LOADER = "BPFLoaderUpgradeab1e11111111111111111111111";
const SYSTEM_PROGRAM = "11111111111111111111111111111111";

if (!args["dry-run"] && !args.keypair)
  throw new Error("--keypair <upgrade authority and registry admin> is required without --dry-run");

const url = await resolveRpc("devnet");
const redact = redactor(url);
const rpc = rpcClient(url);

const pda = (seeds, program) => base58(findProgramAddress(seeds, fromBase58(program)));
const bunkerPause = pda([Buffer.from("pause")], BUNKER_PROGRAM);
const definitionPause = pda([Buffer.from("definition-pause")], REGISTRY_PROGRAM);
const registryConfig = pda([Buffer.from("config")], REGISTRY_PROGRAM);
const bunkerProgramData = pda([fromBase58(BUNKER_PROGRAM)], LOADER);

const exists = async (address) =>
  (await rpc("getAccountInfo", [address, { encoding: "base64" }])).value !== null;

function initializePause(payer, pauseAuthority) {
  return {
    program: BUNKER_PROGRAM,
    accounts: [
      meta(payer, { signer: true, writable: true }),
      meta(payer, { signer: true }),
      meta(bunkerProgramData),
      meta(bunkerPause, { writable: true }),
      meta(SYSTEM_PROGRAM),
    ],
    data: Buffer.concat([discriminator("global:initialize_pause"), fromBase58(pauseAuthority)]),
  };
}

function initializeDefinitionPause(payer, pauseAuthority) {
  return {
    program: REGISTRY_PROGRAM,
    accounts: [
      meta(payer, { signer: true, writable: true }),
      meta(registryConfig),
      meta(payer, { signer: true }),
      meta(definitionPause, { writable: true }),
      meta(SYSTEM_PROGRAM),
    ],
    data: Buffer.concat([
      discriminator("global:initialize_definition_pause"),
      fromBase58(pauseAuthority),
    ]),
  };
}

try {
  const signer = args.keypair ? keypairFile(args.keypair) : undefined;
  const pauseAuthority = args["pause-authority"] ?? signer?.address ?? "(the keypair)";
  const steps = [
    { name: "bunker pause", address: bunkerPause, build: initializePause },
    { name: "definition pause", address: definitionPause, build: initializeDefinitionPause },
  ];

  for (const step of steps) {
    if (await exists(step.address)) {
      console.log(`${step.name} ${step.address} exists`);
      continue;
    }

    console.log(`${step.name} ${step.address}: create, pause authority ${pauseAuthority}`);
    if (args["dry-run"] || signer === undefined) continue;

    const sent = await send(rpc, [signer], [step.build(signer.address, pauseAuthority)]);
    console.log(`  ${sent}`);
  }
} catch (error) {
  console.error(redact(error.stack ?? `${error}`));
  process.exit(1);
}
