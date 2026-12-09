// An ML-DSA-44 bunker owner on devnet, through the service and Kora that `devnet/start.mjs` runs:
//
//     node e2e/devnet-ml-dsa-44.mjs --funder <keypair> [--service <url>] [--doppler]
//
// The key comes from the BIP39 test mnemonic, so each run uses the same owner, bunker and vault. It
// is a test key, and anyone can sign for it. Kora registers the key account and opens the bunker,
// so the service needs a sponsorship that covers the owner (`BUNKER_SPONSOR_OWNERS`). The funder
// pays a small amount into the vault. The vault then sends part of it back to the funder in one
// execute that the ML-DSA-44 key signs. The script prints each transaction signature.
//
// A run after a complete registration gets no registration signature, and a run after the open
// gets no open signature. The RPC comes from `scripts/rpc.mjs`, and `solana` must be on the PATH.

import { execFileSync } from "node:child_process";
import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the key source by path.
import { derive } from "../../packages/owner-keys/src/derive.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the key source by path.
import { DEFAULT_DERIVATION_PATH } from "../../packages/owner-keys/src/path.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the key source by path.
import * as mlDsa44 from "../../packages/owner-keys/src/signers/ml-dsa-44.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the key source by path.
import { BIP39_TEST_MNEMONIC } from "../../packages/owner-keys/src/test-mnemonic.ts";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc, solanaConfig } from "../scripts/rpc.mjs";
import { base58, call, expect, poll, SYSTEM } from "./surfnet.mjs";

const { values: args } = parseArgs({
  options: {
    funder: { type: "string" },
    service: { type: "string", default: "http://127.0.0.1:8790" },
    doppler: { type: "boolean" },
  },
});
if (!args.funder) throw new Error("--funder <keypair> is required");

const SERVICE = args.service;
const RELAY = { type: "relay", relay: "local-kora" };
const SENT_LAMPORTS = 100_000n;
/// The vault keeps at least the rent of an empty account, 890,880 lamports.
const VAULT_FLOOR_LAMPORTS = 1_000_000n;
const OPEN_TEXT = /^open bunker (\w+) with vault (\w+)\n\nNetwork: Devnet$/;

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

const seed = derive(BIP39_TEST_MNEMONIC, "ML-DSA-44", DEFAULT_DERIVATION_PATH);
const key = mlDsa44.mlDsa44PublicKey(seed);
const owner = base58(key.identity);
const signText = (text) =>
  base58(mlDsa44.mlDsa44Sign(seed, [new TextEncoder().encode(text)]).signed[0].signature);
const signedText = (text) => ({ signature: signText(text), signedForm: { kind: "text" } });

const bunker = await call(SERVICE, `/v1/bunker/${owner}`);
const fee = bunker.relay;
expect(fee !== null, "the service relays through Kora");
expect(fee.mint === SYSTEM, "the relay fee is in SOL, which the funder sends");
console.log(`owner ${owner}\nbunker ${bunker.bunker}\nvault ${bunker.vault}`);

const registered = await call(SERVICE, "/v1/owner-keys", {
  ownerKind: mlDsa44.OWNER_ML_DSA_44,
  owner,
  publicKey: Buffer.from(key.publicKey).toString("base64"),
});
expect(registered.owner === owner, "the service registers the key account of this owner");
console.log(`register_key: ${registered.signature ?? "the key account was complete"}`);

const asked = await call(SERVICE, "/v1/wallets", { type: "bunker", owner, execution: RELAY });
const opened =
  asked.openText === null
    ? asked
    : await call(SERVICE, "/v1/wallets", {
        type: "bunker",
        owner,
        ownerKind: mlDsa44.OWNER_ML_DSA_44,
        execution: RELAY,
        ...signedOpen(asked.openText),
      });
expect(opened.wallet.address === bunker.vault, "the setup names the owner's vault");
console.log(`open: ${opened.signature ?? "the bunker was open"}`);

const ready = await poll(
  () => call(SERVICE, `/v1/bunker/${owner}`),
  (read) => read.opened && read.walletRegistered,
  { attempts: 60, intervalMs: 1_000 }
);
expect(ready !== undefined, "the service reads the open bunker and its wallet registration");

const funder = solanaCli(["address", "--keypair", args.funder]).trim();
const funding = SENT_LAMPORTS + VAULT_FLOOR_LAMPORTS + 2n * BigInt(fee.amount);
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

const sent = await relayedSend(funder);
console.log(`send ${SENT_LAMPORTS} lamports to ${funder}: ${sent.join(", ")}`);
seed.fill(0);

/// The owner's signature of the open text, after a check that it names this owner's bunker.
function signedOpen(text) {
  const [, named, vault] = OPEN_TEXT.exec(text) ?? [];
  expect(named === bunker.bunker && vault === bunker.vault, "the open text names this bunker");

  return signedText(text);
}

/// The transfer from the vault to `to`, which the key signs and Kora relays. It answers the
/// signatures of the transactions that landed.
async function relayedSend(to) {
  const started = await call(SERVICE, "/v1/intents", {
    spec: "sdp-intents@1.0",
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
    signatures: [signText(step.text)],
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
