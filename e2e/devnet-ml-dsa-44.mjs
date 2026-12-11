// An ML-DSA-44 bunker owner on devnet, through the service and Kora that `devnet/start.mjs` runs:
//
//     node e2e/devnet-ml-dsa-44.mjs --funder <keypair> [--service <url>] [--doppler]
//
// The key comes from the BIP39 test mnemonic, so each run uses the same owner. It is a test key,
// and anyone can sign for it. Kora registers the key account and opens a bunker with a new create
// key, so the service needs a sponsorship that covers the owner (`BUNKER_SPONSOR_OWNERS`). A run
// uses the first bunker that the owner's key account lists, so only the first run opens one. The
// funder pays a small amount into the vault. The vault then sends part of it back to the funder in
// one execute that the ML-DSA-44 key signs. The script prints each transaction signature.
//
// A run after a complete registration gets no registration signature. The RPC comes from
// `scripts/rpc.mjs`, and `solana` must be on the PATH.

import { execFileSync } from "node:child_process";
import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc, solanaConfig } from "../scripts/rpc.mjs";
import { allowPlaygroundIntents, call, expect, mlDsa44Signer, openBunker, OWNER_ML_DSA_44, RELAY, SYSTEM } from "./surfnet.mjs";

const { values: args } = parseArgs({
  options: {
    funder: { type: "string" },
    service: { type: "string", default: "http://127.0.0.1:8790" },
    doppler: { type: "boolean" },
  },
});
if (!args.funder) throw new Error("--funder <keypair> is required");

const SERVICE = args.service;
const SENT_LAMPORTS = 100_000n;
/// The vault keeps at least the rent of an empty account, 890,880 lamports.
const VAULT_FLOOR_LAMPORTS = 1_000_000n;
const SCOPE_ENTRY_RENT_LAMPORTS = 890_880n;

const rpc = await resolveRpc("devnet");
const redact = redactor(rpc);
const solana = solanaConfig(rpc);

function solanaCli(commandArgs) {
  try {
    return execFileSync("solana", [...commandArgs, "--config", solana.path], { encoding: "utf8" });
  } catch (error) {
    throw new Error(redact(`${error.message}\n${error.stderr ?? ""}`));
  }
}

const signer = mlDsa44Signer();
const owner = signer.address;

const registered = await call(SERVICE, "/v1/owner-keys", {
  ownerKind: OWNER_ML_DSA_44,
  owner,
  publicKey: Buffer.from(signer.publicKey).toString("base64"),
});
expect(registered.owner === owner, "the service registers the key account of this owner");
console.log(`register_key: ${registered.signature ?? "the key account was complete"}`);

const [listed] = (await call(SERVICE, `/v1/owners/${owner}/bunkers?kind=${OWNER_ML_DSA_44}`)).bunkers;
const bunker =
  listed === undefined
    ? await openBunker({ service: SERVICE, owner: signer, feePayer: null })
    : await call(SERVICE, `/v1/bunkers/${listed.bunker}`);
expect(bunker.owner === owner && bunker.walletRegistered, "the service reads the open bunker and its wallet registration");
console.log(`owner ${owner}\nbunker ${bunker.bunker}\nvault ${bunker.vault}`);
console.log(`open: ${listed === undefined ? "a new bunker" : "the bunker was open"}`);

const fee = bunker.relay;
expect(fee !== null, "the service relays through Kora");
expect(fee.mint === SYSTEM, "the relay fee is in SOL, which the funder sends");

const funder = solanaCli(["address", "--keypair", args.funder]).trim();
const widens = bunker.scope.mode === "scoped" && !bunker.scope.entries.some(({ name }) => name === "org:chewing.glass");
const scopeBudget = widens ? SCOPE_ENTRY_RENT_LAMPORTS + BigInt(fee.amount) : 0n;
const funding = SENT_LAMPORTS + VAULT_FLOOR_LAMPORTS + 2n * BigInt(fee.amount) + scopeBudget;
const funded = JSON.parse(
  solanaCli([
    "transfer",
    "--keypair",
    args.funder,
    "--allow-unfunded-recipient",
    "--output",
    "json",
    bunker.vault,
    sol(funding),
  ])
);
console.log(`fund the vault with ${funding} lamports: ${funded.signature}`);

await allowPlaygroundIntents({ service: SERVICE, bunker, owner: signer });
const sent = await relayedSend(funder);
console.log(`send ${SENT_LAMPORTS} lamports to ${funder}: ${sent.join(", ")}`);

/// The transfer from the vault to `to`, which the key signs and Kora relays. It answers the
/// signatures of the transactions that landed.
async function relayedSend(to) {
  const started = await call(SERVICE, "/v1/intents", {
    spec: "sdp-intents@2",
    kind: "plan",
    wallet: { address: bunker.vault, type: "bunker" },
    execution: RELAY,
    options: { validForSeconds: 300 },
    intents: [
      {
        interface: "chewing.glass/token.transfer@^1",
        implementation: "chewing.glass/system.token.transfer@^1",
        inputs: { from: bunker.vault, to, mint: SYSTEM, amount: SENT_LAMPORTS.toString() },
      },
    ],
  });
  const [step, other] = started.next.steps;
  expect(other === undefined && step.signer === owner, "the send is one text that the owner signs");
  expect(step.text.includes("\nNetwork: Devnet\n"), "the send's text names devnet");
  console.log(step.text);

  let answer = await call(SERVICE, "/v1/intents/continue", {
    progress: started.progress,
    signatures: [await signer.signText(step.text)],
    signedForm: { kind: "text" },
  });
  for (let waits = 0; answer.next.kind === "wait" && waits < 60; waits++) {
    await new Promise((resolve) => setTimeout(resolve, 1_000));
    answer = await call(SERVICE, "/v1/intents/continue", { progress: answer.progress });
  }

  expect(answer.next.kind === "done", "the relay lands the send");
  return answer.transactions.map((transaction) => transaction.signature);
}

/// `lamports` in SOL, as `solana transfer` reads an amount.
function sol(lamports) {
  return `${lamports / 1_000_000_000n}.${(lamports % 1_000_000_000n).toString().padStart(9, "0")}`;
}
