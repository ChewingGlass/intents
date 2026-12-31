// A Vector wallet through the service. An Ed25519 owner creates a wallet with its own scope, which holds
// the registry's default entries, and widens the scope with a `scope.widen` that the owner signs. The
// owner creates a wallet with custom entries (the create, then one signed text with a widen, which
// also runs through Kora as one flow with one relay fee), a wallet that follows a shared scope, and a
// wallet that follows a scope that does not exist, which the service refuses. Every create makes an
// own scope. A wallet leaves the shared scope and joins it again with a signed follow, and a Migrate
// rotates a key.
// An ML-DSA-44 owner creates a wallet with its own scope. The owner signs the text of a SOL transfer
// from each wallet. The transfer lands once with an external fee payer, and once through Kora when the
// service runs a relay. The Ed25519 owner also signs one transfer inside a Solana off-chain message.
// The ML-DSA-44 owner holds its signature inline in Verify, and a text that is too large for that
// goes through a signature buffer. A large flow goes with the fee payer. The ML-DSA-44 owner mints a
// Token-2022 token with a generated key through Kora, inline and, with a long URI, through a buffer
// that the page's own payer writes. On a surfnet it also launches a pump.fun coin and sends PYUSD through
// Kora. Both move a mint whose transfer hook can change. Each owner then cancels its unsent texts, once
// through Kora with the relay fee paid from the vault and once with an external fee payer. A text
// that the owner signed before a cancel fails. A wallet's system wallet is the member of a multisig
// that proposes a Token-2022 send from a vault with no SOL and executes it, and a SOL send.
//
// On a surfnet (`e2e/run-all.sh vector.mjs`, or after `e2e/vector-programs.mjs`) the script starts
// the service and Kora. E2E_KORA must name Kora, or the script fails:
//
//   node e2e/vector.mjs [rpc]
//
// On devnet it uses a running service, and the funder pays everything. The RPC comes from
// `scripts/rpc.mjs`. Each run uses new keys, so each run creates new wallets:
//
//   node e2e/vector.mjs --funder <keypair> --service <url> [--doppler]

import { execFileSync, spawn } from "node:child_process";
import { createHash, createPublicKey, randomBytes, verify } from "node:crypto";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { parseArgs } from "node:util";

// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the transaction sender.
import { keypairFile, meta, newSigner, send } from "../devnet/transactions.mjs";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the generated keys by path.
import { GeneratedKey } from "../packages/intents-client/src/new-keys.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the helper by path.
import { signedFormWire, vectorEnvelope } from "../packages/intents-client/src/owner-signature.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the helper by path.
import {
  bunkerName,
  LABEL_BOOK_BYTES,
  openBunkerFunding,
  openBunkerPlan,
  scopeName,
} from "../packages/intents-client/src/open-bunker.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the helper by path.
import { DEVNET_VECTOR_PROGRAMS, reviewVectorCreate, scopeGuardsOf } from "../packages/intents-client/src/vector-create-review.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the helper by path.
import { reviewScopeSetup } from "../packages/intents-client/src/vector-setup-review.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the key source by path.
import { mlDsa44PublicKey, mlDsa44Sign } from "../packages/owner-keys/src/signers/ml-dsa-44.ts";
// biome-ignore lint/style/noRestrictedImports: The intents scripts have no package, so Node loads the verifier by path.
import { Verifier } from "../packages/intents-verifier/src/index.ts";
// biome-ignore lint/style/noRestrictedImports: The standalone intents scripts share the RPC resolver.
import { redactor, resolveRpc } from "../scripts/rpc.mjs";
import {
  base58,
  call,
  expect,
  fromBase58,
  keypair,
  pause,
  poll,
  publishDefinitions,
  REGISTRY,
  rpcClient,
  sendSigned,
  SYSTEM,
  textSigner,
} from "./surfnet.mjs";

const { values: args, positionals } = parseArgs({
  options: {
    funder: { type: "string" },
    service: { type: "string", default: "http://127.0.0.1:8790" },
    doppler: { type: "boolean" },
  },
  allowPositionals: true,
  strict: false,
});

const DEVNET = args.funder !== undefined;
const SERVICE = DEVNET ? args.service : "http://127.0.0.1:8787";
const RPC = DEVNET ? await resolveRpc("devnet") : (positionals[0] ?? "http://127.0.0.1:8899");
const redact = DEVNET ? redactor(RPC) : (text) => text;
const rpc = rpcClient(RPC);
const ED25519_VERIFIER = "3ugByV8AwyDqogygjeoizisxANiNqexbnws2zBzSjjUM";
const ED25519_SPKI_PREFIX = Buffer.from("302a300506032b6570032100", "hex");
const OWNER_FUNDS = 70_000_000;
const PAYER_FUNDS = 500_000_000;
const WALLET_FUNDS = 10_000_000;
const SENT_LAMPORTS = 1_000_000;
const GUARD_CAP_LAMPORTS = "10000000";
const SCOPE_RENT_CAP = "4000000";
const SCOPE_DEFAULT_RULES = ["org:solana.org"];
const TOKEN_2022 = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
const PYUSD = "2b1kV6DkPAnxd5ixfnxCpjxmKwqjjaYmCZfHsFu24GXo";
const LAUNCH_LAMPORTS = "10000000";
const MULTISIG_CREATOR_FUNDS = 100_000_000;
const MEMBER_FUNDS = 60_000_000;
const VAULT_FUNDS = 5_000_000;

const children = [];
process.on("exit", () => {
  for (const child of children) child.kill();
});

/// The service and Kora on a surfnet, through the playground's launcher. It fails when E2E_KORA
/// names no executable. The definitions come from a registry authority that this script funds.
async function startSurfnetStack() {
  const folder = `${process.env.E2E_OUT ?? new URL("../target/vector-e2e", import.meta.url).pathname}/wallets/`;
  mkdirSync(folder, { recursive: true });

  const authority = keypair(folder, "authority", { keep: true });
  await rpc("surfnet_setAccount", [authority.address, { lamports: 100_000_000_000 }]);
  await publishDefinitions(rpc, RPC, authority);

  const kora = process.env.E2E_KORA ?? "";
  if (!existsSync(kora))
    throw new Error("E2E_KORA names no Kora. Run `e2e/run-all.sh --build` or `node programs/tools/build-kora.mjs`.");

  const launcher = new URL("../programs/tools/playground-service.mjs", import.meta.url).pathname;
  children.push(
    spawn("node", [launcher, RPC, kora, SERVICE.replace("http://", "")], {
      stdio: "inherit",
      env: { ...process.env, INTENTS_CLUSTER: "localnet" },
    })
  );

  const up = await poll(
    () =>
      fetch(`${SERVICE}/health`).then(
        () => true,
        () => false
      ),
    Boolean,
    { attempts: 1200, intervalMs: 50 }
  );
  if (!up) throw new Error(`${SERVICE} did not start`);
}

/// Sets the balance of `address` on a surfnet, or sends the difference from the funder on devnet.
async function fund(address, lamports) {
  if (!DEVNET) return rpc("surfnet_setAccount", [address, { lamports }]);

  const funder = keypairFile(args.funder);
  const data = Buffer.alloc(12);
  data.writeUInt32LE(2);
  data.writeBigUInt64LE(BigInt(lamports), 4);
  const transfer = {
    program: SYSTEM,
    accounts: [
      meta(funder.address, { signer: true, writable: true }),
      meta(address, { writable: true }),
    ],
    data,
  };

  return send(rpc, [funder], [transfer]);
}

/// Waits until `signature` confirms. The service holds an account that it read as absent for
/// 400 ms more, so the wait lasts past that too.
async function confirmed(signature) {
  const done = (seen) =>
    Boolean(seen?.err) || ["confirmed", "finalized"].includes(seen?.confirmationStatus);
  const status = await poll(
    async () => (await rpc("getSignatureStatuses", [[signature]])).value[0],
    done,
    { attempts: 600, intervalMs: 100 }
  );
  if (!status || status.err)
    throw new Error(`${signature} did not land: ${JSON.stringify(status?.err)}`);

  await pause(600);

  return signature;
}

/// Signs the legacy or v1 message that the service built as its only signer, sends it, and waits.
async function land(messageBytes, signer) {
  const message = Buffer.from(messageBytes, "base64");
  const v1 = message[0] === 0x81;
  if (!v1 && message[0] !== 1) throw new Error("the message needs a signer besides its payer");

  const id = await sendSigned(rpc, message, [signer]).catch((error) => {
    throw new Error(redact(error.message));
  });
  console.log(`  ${v1 ? "v1" : "legacy"} message ${message.length} bytes`);

  return confirmed(id);
}

const balance = async (address) =>
  BigInt((await rpc("getBalance", [address, { commitment: "confirmed" }])).value);

/// The amount of `mint` that `owner` holds in its token accounts, in base units.
async function tokenBalance(owner, mint) {
  const accounts = await rpc("getTokenAccountsByOwner", [owner, { mint }, { encoding: "jsonParsed", commitment: "confirmed" }]);

  return accounts.value.reduce((sum, account) => sum + BigInt(account.account.data.parsed.info.tokenAmount.amount), 0n);
}

const transferIntent = (from, to) => ({
  interface: "solana.org/token.transfer@^1",
  implementation: "solana.org/system.token.transfer@^1",
  inputs: { from, to, mint: SYSTEM, amount: String(SENT_LAMPORTS) },
});

/// Lands the transactions of a submit: an ML-DSA-44 owner's signature buffer first, then the Verify,
/// then the close of the buffer. It answers the signature of the Verify.
async function landSubmitted(submitted, payer) {
  for (const message of submitted.kind === "buffered" ? submitted.signatureBufferMessages : []) {
    console.log(`fill the signature buffer: ${await land(message, payer)}`);
  }

  const landed = await land(submitted.messageBytes, payer);
  if (submitted.kind === "buffered") console.log(`close the signature buffer: ${await land(submitted.closeMessageBytes, payer)}`);

  return landed;
}

/// The owner signs the text of a transfer from `wallet`, raw or with `enveloped` inside an off-chain
/// message. An external fee payer sends it, or Kora does with `relay`. It answers the signature.
async function transfer({ owner, payer, wallet, relay, enveloped = false }) {
  const to = (await textSigner()).address;
  const plan = {
    spec: "intents@1",
    kind: "plan",
    intents: [transferIntent(wallet.systemWallet, to)],
    ...(relay ? {} : { payers: { fee: payer.address } }),
  };
  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", {
    wallet: wallet.wallet,
    plan,
    relay,
  });

  expect(
    prepared.signer === owner.address && prepared.systemWallet === wallet.systemWallet,
    "the text names the owner and the wallet"
  );
  expect(
    typeof prepared.display === "string" &&
      Array.isArray(prepared.guarantees) &&
      prepared.guarantees.every(Array.isArray) &&
      Array.isArray(prepared.keptOutputs),
    "the preview carries display, guarantees and keptOutputs"
  );
  console.log(prepared.text);

  const signed = enveloped
    ? await offchainSigned(owner, prepared.text)
    : { signature: await owner.sign(new TextEncoder().encode(prepared.text)), envelope: undefined };
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", {
    preview: prepared.preview,
    signature: Buffer.from(signed.signature).toString("base64"),
    ...(signed.envelope === undefined ? {} : { envelope: signed.envelope }),
  });
  if (owner.scheme === "mlDsa44") {
    expect(
      submitted.kind !== "buffered",
      "the ML-DSA-44 signature is inline, so the submit has no buffer messages"
    );
  }

  const landed = relay
    ? await confirmed(submitted.signature)
    : await landSubmitted(submitted, payer);
  expect((await landedVersion(landed)) === 1, "the transaction lands as v1");
  expect(
    (await balance(to)) === BigInt(SENT_LAMPORTS),
    `the recipient holds ${SENT_LAMPORTS} lamports`
  );

  return landed;
}

/// The owner signs `text` inside a Solana off-chain message v0, as a Ledger signs it. The verifier
/// reads the signed bytes back to the envelope that the submit carries.
async function offchainSigned(owner, text) {
  const content = new TextEncoder().encode(text);
  const form = { kind: "offchainV0", applicationDomain: SYSTEM, format: 1, signers: [owner.address] };
  const length = Buffer.alloc(2);
  length.writeUInt16LE(content.length);
  const signedMessage = Uint8Array.from([
    ...Buffer.from("\xffsolana offchain", "latin1"),
    ...signedFormWire(form),
    ...length,
    ...content,
  ]);
  const signature = await owner.sign(signedMessage);
  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  const envelope = vectorEnvelope(verifier, owner.address, text, { signature, signedMessage });
  expect(
    envelope === Buffer.from(signedFormWire(form)).toString("base64"),
    "the verifier reads the off-chain message back to its envelope"
  );

  return { signature, envelope };
}

const SOL_LINE = (name, text) => text.match(new RegExp(`^${name}: (?:up to )?(\\d+\\.\\d+) SOL`, "m"));
const toLamports = (match) => BigInt(Math.round(Number(match[1]) * 1e9));

/// The owner labels an address through Kora. The wallet's system wallet pays the rent of the new
/// book, up to the cap that the text states in its `Rent:` line, and the relay fee. Kora pays only
/// the network fee.
async function relayedLabel({ owner, wallet }) {
  const labeled = (await textSigner()).address;
  const plan = {
    spec: "intents@1",
    kind: "plan",
    intents: [
      {
        interface: "solana.org/labels.add@^1",
        implementation: "solana.org/intents.labels.add@^1",
        inputs: {
          owner: wallet.systemWallet,
          addresses: [labeled],
          labels: ["relayed"],
          kinds: ["wallet"],
        },
      },
    ],
  };
  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", {
    wallet: wallet.wallet,
    plan,
    relay: true,
  });
  console.log(prepared.text);

  const rent = SOL_LINE("Rent", prepared.text);
  const relay = SOL_LINE("Relay", prepared.text);
  expect(
    rent !== null && /\nRent: up to \S+ SOL\nRelay: /.test(prepared.text),
    "the text states the rent that the system wallet pays, before the relay line"
  );
  expect(relay !== null, "the text states the relay fee");

  const before = await balance(wallet.systemWallet);
  const signature = Buffer.from(await owner.sign(new TextEncoder().encode(prepared.text))).toString(
    "base64"
  );
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", {
    preview: prepared.preview,
    signature,
  });
  const landed = await confirmed(submitted.signature);
  const spent = before - (await balance(wallet.systemWallet));
  expect(
    spent > toLamports(relay) && spent <= toLamports(rent) + toLamports(relay),
    `the system wallet paid the relay fee and rent within the cap (${spent} lamports)`
  );

  return landed;
}

/// The version of the landed transaction `signature`.
async function landedVersion(signature) {
  const options = { encoding: "base64", commitment: "confirmed", maxSupportedTransactionVersion: 1 };

  return (await rpc("getTransaction", [signature, options]))?.version;
}

/// The main nonce of a Vector account: the first 32 bytes of its data.
async function mainNonce(address) {
  const account = await rpc("getAccountInfo", [address, { encoding: "base64", commitment: "confirmed" }]);

  return Buffer.from(account.value.data[0], "base64").subarray(0, 32).toString("hex");
}

/// The owner cancels every unsent text of `wallet`. With `unsent`, the submitted message of a text
/// that the owner signed before the cancel, the script checks that the message then fails. With
/// `relay`, Kora sends the cancel and the vault pays the relay fee, which the text states.
async function cancelUnsent({ owner, payer, wallet, unsent = null, relay = false }) {
  const before = await mainNonce(wallet.wallet);
  const vaultBefore = await balance(wallet.systemWallet);
  const prepared = await call(SERVICE, "/v1/vector-wallets/cancel", {
    wallet: wallet.wallet,
    lane: null,
    ...(relay ? { relay } : { payer: payer.address }),
  });
  const relayLine = relay ? /^cancel every unsent text\nRelay: \S+ SOL to \S+\nNetwork: / : /^cancel every unsent text\nNetwork: /;
  expect(
    relayLine.test(prepared.text) && prepared.lane === null,
    `the ${relay ? "relayed " : ""}cancel text has no lane and no validity window`
  );
  console.log(prepared.text);

  const signature = Buffer.from(await owner.sign(new TextEncoder().encode(prepared.text))).toString("base64");
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", { preview: prepared.preview, signature });
  expect(
    submitted.kind !== "buffered",
    "the cancel signature is inline, so the submit has no buffer messages"
  );
  const landed = relay ? await confirmed(submitted.signature) : await landSubmitted(submitted, payer);
  expect((await mainNonce(wallet.wallet)) !== before, "the cancel moves the main nonce");
  if (relay) {
    expect((await balance(wallet.systemWallet)) < vaultBefore, "the vault paid the relay fee");
  }

  if (unsent !== null) {
    const refused = await land(unsent, payer).then(
      () => false,
      () => true
    );
    expect(refused, "a text that the owner signed before the cancel fails");
  }

  return landed;
}

/// The submitted message of a transfer text that the owner signs and nobody sends.
async function unsentTransfer(owner, payer, wallet) {
  const to = (await textSigner()).address;
  const plan = {
    spec: "intents@1",
    kind: "plan",
    intents: [transferIntent(wallet.systemWallet, to)],
    payers: { fee: payer.address },
  };
  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet: wallet.wallet, plan, relay: false });
  const signature = Buffer.from(await owner.sign(new TextEncoder().encode(prepared.text))).toString("base64");
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", { preview: prepared.preview, signature });

  return submitted.messageBytes;
}

/// The owner signs a change of the wallet's own scope, whose authority is the system wallet, and an
/// external fee payer sends it. The scope then holds the new maximum message age.
async function changeScope(owner, payer, wallet) {
  const scope = await ownScopeAddress(wallet.systemWallet);
  const intent = {
    interface: "solana.org/scope.setMaxMessageAge@^1",
    implementation: "solana.org/intents.scope.setMaxMessageAge@^1",
    inputs: { authority: wallet.systemWallet, scope, seconds: "120" },
  };
  const plan = { spec: "intents@1", kind: "plan", intents: [intent], payers: { fee: payer.address } };
  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet: wallet.wallet, plan, relay: false });
  expect(prepared.text.includes("in place of 300 seconds"), "the text names the age that it replaces");
  console.log(prepared.text);

  const signature = Buffer.from(await owner.sign(new TextEncoder().encode(prepared.text))).toString("base64");
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", { preview: prepared.preview, signature });
  const landed = await landSubmitted(submitted, payer);
  expect((await readScope(scope)).maximumAge === 120, "the scope holds a maximum message age of 120 seconds");

  return landed;
}

async function listed(owner, wallet) {
  const { wallets } = await call(SERVICE, "/v1/vector-wallets/discover", {
    owner: owner.address,
    scheme: owner.scheme,
    through: 9,
  });
  const found = wallets.find(
    (entry) => entry.address === wallet.wallet && entry.systemWallet === wallet.systemWallet
  );
  expect(found !== undefined, "discover lists the wallet");
  expect(found.scope === (await ownScopeAddress(wallet.systemWallet)), "discover names the own scope of the wallet");
}

/// The scope account `address`, from the registry's layout after the 8-byte discriminator: the
/// authority at 38, the maximum age at 70 and the followed scope at 76 of a 524-byte header, then a
/// u32 count and entries of 536 bytes with the rule at 32 and its length at 248.
async function readScope(address) {
  const account = await rpc("getAccountInfo", [address, { encoding: "base64", commitment: "confirmed" }]);
  const data = Buffer.from(account.value.data[0], "base64");
  const count = data.readUInt32LE(532);
  const rules = Array.from({ length: count }, (_, index) => {
    const entry = 536 + 536 * index;

    return data.subarray(entry + 32, entry + 32 + data[entry + 248]).toString("utf8");
  });
  const follows = data.subarray(8 + 76, 8 + 108);

  return {
    authority: base58(data.subarray(8 + 38, 8 + 70)),
    maximumAge: data.readUInt32LE(8 + 70),
    follows: follows.every((byte) => byte === 0) ? null : base58(follows),
    rules: rules.sort(),
  };
}

async function expectScope(wallet, rules, text) {
  const scope = await readScope(wallet.scope);
  expect(
    scope.authority === wallet.systemWallet && scope.rules.join() === [...rules].sort().join(),
    `${text}: ${scope.rules.join(", ")}`
  );
}

/// The lamports that a create sends to the system wallet for the open text, as a decimal string.
async function openFunding(addedEntries) {
  const rent = async (size) => BigInt(await rpc("getMinimumBalanceForRentExemption", [size]));

  return String(openBunkerFunding({ labelBook: await rent(LABEL_BOOK_BYTES), entry: await rent(536), addedEntries }));
}

/// The page's review of the create that the service answered: the page rebuilds the transactions from
/// its own values and the answer must match them. It runs on devnet, whose program ids the page knows.
async function expectReviewedCreate(created, { owner, payer, index, followed, fundLamports }) {
  if (!DEVNET) return;

  const followedAccount =
    followed === undefined ? null : await rpc("getAccountInfo", [followed, { encoding: "base64", commitment: "confirmed" }]);
  const follows =
    followedAccount === null
      ? null
      : {
          address: followed,
          guards: scopeGuardsOf(
            {
              owner: followedAccount.value.owner,
              data: Buffer.from(followedAccount.value.data[0], "base64"),
            },
            DEVNET_VECTOR_PROGRAMS.registry
          ),
        };

  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  const reviewed = await reviewVectorCreate(verifier, {
    programs: DEVNET_VECTOR_PROGRAMS,
    owner: owner.scheme === "mlDsa44" ? { scheme: "mlDsa44", publicKey: owner.address } : { scheme: "ed25519", key: owner.address },
    follows,
    index,
    payer: payer.address,
    fundLamports: fundLamports === undefined ? null : BigInt(fundLamports),
    messages: created.messages,
  });
  expect(
    reviewed.wallet === created.wallet && reviewed.systemWallet === created.systemWallet && reviewed.scope === created.scope,
    "the page's review passes the create that the service answered"
  );
}

/// The page's review of the setup that the service answered, from the request that the page sent.
async function expectReviewedSetup(setup, body) {
  if (!DEVNET) return;

  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  const reviewed = await reviewScopeSetup(verifier, {
    programs: DEVNET_VECTOR_PROGRAMS,
    owner: body.owner,
    scopeIndex: body.scopeIndex,
    walletIndex: body.walletIndex,
    rules: body.rules,
    guardLamports: body.guardLamports === null ? null : BigInt(body.guardLamports),
    messages: setup.messages,
  });
  expect(
    reviewed.wallet === setup.wallet && reviewed.systemWallet === setup.systemWallet && reviewed.scope === setup.scope,
    "the page's review passes the setup that the service answered"
  );
}

/// Creates the wallet at `index` with its own scope and opens the bunker, as the wallet does. The
/// create sends the system wallet the rent of the open text, and the owner signs one text that
/// labels the wallet and, with `entries`, edits the own scope. `relay` sends that text through Kora.
async function createOwn(owner, payer, index, { entries, relay = false, name } = {}) {
  const edit = entries === undefined ? undefined : { defaults: SCOPE_DEFAULT_RULES, entries, maxRent: SCOPE_RENT_CAP };
  const added = entries === undefined ? 0 : entries.filter((entry) => !SCOPE_DEFAULT_RULES.includes(entry)).length;
  const fundLamports = await openFunding(added);
  const created = await call(SERVICE, "/v1/vector-wallets/create", {
    owner: owner.address,
    payer: payer.address,
    index,
    fundLamports,
  });
  expect(created.scope === (await ownScopeAddress(created.systemWallet)), "a create makes an own scope");
  await expectReviewedCreate(created, { owner, payer, index, fundLamports });
  console.log(`create the wallet ${created.wallet} with its own scope ${created.scope}: ${await land(created.messages[0], payer)}`);

  const label = name ?? bunkerName(index);
  const { payers, ...plan } = openBunkerPlan({
    systemWallet: created.systemWallet,
    index,
    name,
    payer: payer.address,
    scope: edit && { ...edit, scope: created.scope },
  });
  const removed = entries === undefined ? 0 : SCOPE_DEFAULT_RULES.filter((rule) => !entries.includes(rule)).length;
  const steps = 1 + (added > 0 ? 1 : 0) + (removed > 0 ? 1 : 0);
  expect(plan.intents.length === steps, "the open step and the custom entries are one plan");

  const opening = relay ? plan : { ...plan, payers };
  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet: created.wallet, plan: opening, relay });
  console.log(prepared.text);
  const printed = (text) => (/\s/.test(text) ? `"${text}"` : text);
  const scopeLabel = scopeName(label, index);
  expect(
    prepared.text.includes(
      `open bunker ${created.systemWallet} as ${printed(label)} and label its scope as ${printed(scopeLabel)}, where`
    ),
    "the text opens the bunker with its label and the label of its scope"
  );
  expect(
    steps === 1 || new RegExp(`^${steps}\\. \\S+@\\S+$`, "m").test(prepared.text),
    "the open step and the custom entries are one flow text"
  );

  const before = await balance(created.systemWallet);
  const signature = Buffer.from(await owner.sign(new TextEncoder().encode(prepared.text))).toString("base64");
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", { preview: prepared.preview, signature });
  const landed = relay ? await confirmed(submitted.signature) : await landSubmitted(submitted, payer);
  console.log(`open the bunker ${created.wallet}${relay ? " through Kora" : ""}: ${landed}`);

  expect((await balance(created.systemWallet)) < before, "the system wallet paid the rent of the open text");
  await expectLabel(created, label, scopeLabel);
  if (entries !== undefined) await expectScope(created, entries, "the scope holds the custom entries");
  await fund(created.systemWallet, WALLET_FUNDS);

  return created;
}

/// The wallet's own label book holds `name` for the system wallet and `scopeLabel` for its own scope.
async function expectLabel(wallet, name, scopeLabel) {
  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  const emptyBookName = createHash("sha256").update("").digest();
  const book = verifier.programAddress(REGISTRY, [Buffer.from("labels"), fromBase58(wallet.systemWallet), emptyBookName]);
  const account = await rpc("getAccountInfo", [book, { encoding: "base64", commitment: "confirmed" }]);
  const data = account.value === null ? Buffer.alloc(0) : Buffer.from(account.value.data[0], "base64");
  expect(
    data.includes(Buffer.from(name)) && data.includes(fromBase58(wallet.systemWallet)),
    `the wallet's own book labels it ${name}`
  );
  expect(
    data.includes(Buffer.from(scopeLabel)) && data.includes(fromBase58(wallet.scope)),
    `the wallet's own book labels its scope ${scopeLabel}`
  );
}

/// Lands a plan that the wallet's owner signs, as `runIntent` does, and labels the signature.
const signedEdit = async ({ owner, payer, wallet, plan, label }) => {
  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet: wallet.wallet, plan, relay: false });
  console.log(prepared.text);

  const signature = Buffer.from(await owner.sign(new TextEncoder().encode(prepared.text))).toString("base64");
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", { preview: prepared.preview, signature });
  console.log(`${label}: ${await landSubmitted(submitted, payer)}`);
};

async function openWallet(owner, payer) {
  const created = await createOwn(owner, payer, 0);
  await expectScope(created, SCOPE_DEFAULT_RULES, "the own scope holds the default entries");
  await listed(owner, created);

  console.log(
    `send with the external fee payer: ${await transfer({ owner, payer, wallet: created, relay: false })}`
  );
  console.log(`send through Kora: ${await transfer({ owner, payer, wallet: created, relay: true })}`);
  console.log(
    `send signed through an off-chain message: ${await transfer({ owner, payer, wallet: created, relay: false, enveloped: true })}`
  );
  console.log(`label through Kora: ${await relayedLabel({ owner, wallet: created })}`);

  const unsent = await unsentTransfer(owner, payer, created);
  console.log(`relayed cancel: ${await cancelUnsent({ owner, payer, wallet: created, unsent, relay: true })}`);
  console.log(`cancel every unsent text: ${await cancelUnsent({ owner, payer, wallet: created })}`);
}

/// An ML-DSA-44 owner. Its address is the base64 public key, which the routes take as the owner.
function mlDsa44Owner() {
  const seed = randomBytes(32);
  const { publicKey } = mlDsa44PublicKey(seed);
  const sign = async (bytes) => mlDsa44Sign(seed, [bytes]).signed[0].signature;

  return { address: Buffer.from(publicKey).toString("base64"), scheme: "mlDsa44", sign };
}

/// An ML-DSA-44 owner creates a wallet in the transactions that write and expand its key, and sends
/// SOL from it through a signature buffer.
async function mlDsaWallet(payer) {
  const owner = mlDsa44Owner();
  const created = await call(SERVICE, "/v1/vector-wallets/create", {
    owner: owner.address,
    scheme: owner.scheme,
    payer: payer.address,
    index: 0,
    fundLamports: await openFunding(0),
  });
  expect(
    created.messages.length > 1,
    "the ML-DSA-44 create is several messages"
  );
  await expectReviewedCreate(created, { owner, payer, index: 0, fundLamports: await openFunding(0) });

  for (const message of created.messages) {
    console.log(`create the ML-DSA-44 wallet ${created.wallet}: ${await land(message, payer)}`);
  }

  const plan = openBunkerPlan({ systemWallet: created.systemWallet, index: 0, payer: payer.address });
  await signedEdit({ owner, payer, wallet: created, plan, label: `open the ML-DSA-44 bunker ${created.wallet}` });
  await expectLabel(created, bunkerName(0), scopeName(bunkerName(0), 0));
  await fund(created.systemWallet, WALLET_FUNDS);
  await listed(owner, created);

  console.log(
    `send from the ML-DSA-44 wallet: ${await transfer({ owner, payer, wallet: created, relay: false })}`
  );
  console.log(`relayed ML-DSA-44 send: ${await transfer({ owner, payer, wallet: created, relay: true })}`);
  console.log(`ML-DSA-44 relayed buffered flow of six sends: ${await relayedBufferedFlow({ owner, payer, wallet: created })}`);
  console.log(`ML-DSA-44 mint with a generated key through Kora: ${await mlDsaMint({ owner, payer, wallet: created })}`);
  console.log(`ML-DSA-44 large mint through Kora with a buffer: ${await bufferedMint({ owner, payer, wallet: created })}`);
  if (!DEVNET) {
    await allowOrganization({ owner, payer, wallet: created, organization: "chewing.glass" });
    console.log(`ML-DSA-44 pump.fun launch through Kora: ${await relayedLaunch({ owner, payer, wallet: created })}`);
    console.log(`ML-DSA-44 PYUSD send through Kora: ${await relayedPyusdSend({ owner, payer, wallet: created })}`);
  }

  const unsent = await unsentTransfer(owner, payer, created);
  console.log(
    `relayed cancel of the ML-DSA-44 wallet: ${await cancelUnsent({ owner, payer, wallet: created, unsent, relay: true })}`
  );
  console.log(
    `cancel the ML-DSA-44 wallet's unsent texts: ${await cancelUnsent({ owner, payer, wallet: created })}`
  );
}

const BUFFERED_FLOW_STEPS = 6;

/// An ML-DSA-44 flow whose transaction is over 4,096 bytes with the signature inline. Kora sends it
/// with a signature buffer that the page's payer writes.
async function relayedBufferedFlow({ owner, payer, wallet }) {
  const to = await Promise.all(Array.from({ length: BUFFERED_FLOW_STEPS }, async () => (await textSigner()).address));
  const intents = to.map((recipient) => transferIntent(wallet.systemWallet, recipient));
  const plan = { spec: "intents@1", kind: "plan", intents };
  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  const landed = await relayedMlDsaFlow({ verifier, owner, payer, wallet, plan, newKeys: [] });
  for (const recipient of to) {
    expect((await balance(recipient)) === BigInt(SENT_LAMPORTS), "each recipient holds its transfer");
  }

  return landed;
}

const BUFFERED_MINT_SENDS = 3;

/// A large ML-DSA-44 text: a mint and sends whose transaction is over 4,096 bytes with the signature
/// inline. Kora sends it with a signature buffer that the page's payer writes, and the mint's key
/// co-signs. The text limit of the registry stops a mint alone from reaching that size.
async function bufferedMint({ owner, payer, wallet }) {
  const { mint, plan: mintOnly } = await mintPlan(wallet.systemWallet);
  const to = await Promise.all(Array.from({ length: BUFFERED_MINT_SENDS }, async () => (await textSigner()).address));
  const sends = to.map((recipient) => transferIntent(wallet.systemWallet, recipient));
  const plan = { ...mintOnly, intents: [...mintOnly.intents, ...sends] };
  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  const withoutWriter = await call(SERVICE, "/v1/vector-wallets/prepare", {
    wallet: wallet.wallet,
    plan,
    relay: true,
  }).then(
    () => null,
    (error) => error.message
  );
  expect(
    withoutWriter?.includes("send it without the relay") && withoutWriter.includes("signatureWriter"),
    `the relay needs signatureWriter for a mint with sends (${withoutWriter})`
  );

  const landed = await relayedMlDsaFlow({ verifier, owner, payer, wallet, plan, newKeys: [mint] });
  const account = await rpc("getAccountInfo", [mint.address, { encoding: "base64", commitment: "confirmed" }]);
  expect(account.value?.owner === TOKEN_2022, "the new mint exists and Token-2022 owns it");

  return landed;
}

/// A Token-2022 mint with metadata whose key the script generates, as a plan for `systemWallet`.
async function mintPlan(systemWallet) {
  const mint = await GeneratedKey.generate();
  const metadata = { name: "Glass Coin", symbol: "GLS", uri: "https://example.com/glass.json" };
  // The quote of `token2022.create.quote`: the rent of 319 bytes and the metadata's UTF-8 bytes.
  const size = 319 + Object.values(metadata).reduce((total, text) => total + Buffer.byteLength(text), 0);
  const rent = String(await rpc("getMinimumBalanceForRentExemption", [size]));
  const intent = {
    interface: "solana.org/token.create@^3",
    implementation: "solana.org/token2022.create@^3",
    inputs: { creator: systemWallet, mint: mint.address, ...metadata, supply: "1000", mintRent: rent, maxCost: rent },
  };

  return { mint, plan: { spec: "intents@1", kind: "plan", intents: [intent] } };
}

async function expectRelayRefusesPriorityFee(wallet, plan) {
  const priced = { ...plan, options: { priorityFeeLamports: 1 } };
  const refusedFee = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet, plan: priced, relay: true }).then(
    () => null,
    (error) => error.message
  );
  expect(refusedFee?.includes("a Vector relay pays no priority fee"), "the relay refuses a priority fee");
}

/// The compute units that a landed transaction consumed.
async function computeUnits(signature) {
  const options = { encoding: "base64", commitment: "confirmed", maxSupportedTransactionVersion: 1 };

  return (await rpc("getTransaction", [signature, options]))?.meta?.computeUnitsConsumed;
}

/// An ML-DSA-44 owner signs a flow that Kora sends. The page's payer writes the signature buffer when
/// the signature does not fit inline. The verifier then approves the submitted message, the keys that
/// the page generated sign it, and Kora sends it. The payer closes the buffer after that.
async function relayedMlDsaFlow({ verifier, owner, payer, wallet, plan, newKeys }) {
  const review = {
    cluster: DEVNET ? "devnet" : "localnet",
    wallet: wallet.wallet,
    signer: owner.address,
    plan,
    relay: true,
    signatureWriter: payer.address,
  };
  const request = { wallet: wallet.wallet, plan, relay: true, signatureWriter: payer.address };
  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", request);
  const reviewed = await verifier.reviewVectorText({ ...review, text: prepared.text, message: prepared.message }, RPC);
  const signature = await owner.sign(new TextEncoder().encode(reviewed.text));
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", {
    preview: prepared.preview,
    signature: Buffer.from(signature).toString("base64"),
  });
  const buffered = submitted.kind === "buffered";
  expect(submitted.kind !== "landed", "the relay sends nothing before the page approves the message");
  expect(!buffered || submitted.signatureWriter === payer.address, "the submit names the page's payer as the writer");
  expect(
    submitted.coSigners.join() === newKeys.map((key) => key.address).join(),
    "the new keys sign beside Kora"
  );
  console.log(`the signature is ${buffered ? "in a buffer" : "inline in Verify"}`);

  for (const message of buffered ? submitted.signatureBufferMessages : []) {
    console.log(`fill the signature buffer: ${await land(message, payer)}`);
  }

  const message = Buffer.from(submitted.messageBytes, "base64");
  const approval = {
    cluster: review.cluster,
    wallet: wallet.wallet,
    commitment: reviewed.commitment,
    signature: base58(signature),
  };
  const tampered = Uint8Array.from(message);
  tampered[tampered.length - 1] ^= 1;
  const refusedTamper = await verifier.approveVectorRelay(tampered, RPC, approval).then(
    () => false,
    () => true
  );
  expect(refusedTamper, "the page refuses a transaction that differs from the reviewed one");

  const approved = await verifier.approveVectorRelay(message, RPC, approval);
  const signatures = await Promise.all(
    newKeys.map(async (key) => ({ address: key.address, signature: base58(await key.sign(approved)) }))
  );
  const named = buffered ? { signatureWriter: submitted.signatureWriter } : {};
  if (buffered) {
    const other = (await textSigner()).address;
    const refusedWriter = await call(SERVICE, "/v1/vector-wallets/relay", {
      messageBytes: submitted.messageBytes,
      signatures,
      signatureWriter: other,
    }).then(
      () => false,
      () => true
    );
    expect(refusedWriter, "the relay refuses a message with another signatureWriter");
  }

  const relayed = await call(SERVICE, "/v1/vector-wallets/relay", {
    messageBytes: submitted.messageBytes,
    signatures,
    ...named,
  });
  const landed = await confirmed(relayed.signature);
  console.log(
    `relayed message ${message.length} bytes, ${await computeUnits(landed)} compute units, version ${await landedVersion(landed)}`
  );
  if (submitted.kind === "buffered")
    console.log(`close the signature buffer: ${await land(submitted.closeMessageBytes, payer)}`);

  return landed;
}

/// An ML-DSA-44 owner mints a token with a generated key through Kora.
async function mlDsaMint({ owner, payer, wallet }) {
  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  await fund(wallet.systemWallet, 100_000_000);
  const { mint, plan } = await mintPlan(wallet.systemWallet);
  await expectRelayRefusesPriorityFee(wallet.wallet, plan);

  const landed = await relayedMlDsaFlow({ verifier, owner, payer, wallet, plan, newKeys: [mint] });
  const account = await rpc("getAccountInfo", [mint.address, { encoding: "base64", commitment: "confirmed" }]);
  expect(account.value?.owner === TOKEN_2022, "the new mint exists and Token-2022 owns it");

  return landed;
}

/// Launches a pump.fun coin through Kora. The program creates the mint in the transaction, so Kora
/// cannot read the mint before the send.
async function relayedLaunch({ owner, payer, wallet }) {
  const mint = await GeneratedKey.generate();
  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  const quote = await call(SERVICE, "/v1/read", {
    interface: "chewing.glass/token.launch.quote@^1",
    implementation: "chewing.glass/pumpFun.curve.launch.quote@^1",
    inputs: { quote: SYSTEM, amount: LAUNCH_LAMPORTS },
  });
  const launch = {
    interface: "chewing.glass/token.launch@^1",
    implementation: "chewing.glass/pumpFun.curve.launch@^1",
    inputs: {
      creator: wallet.systemWallet,
      mint: mint.address,
      name: "Glass Coin",
      symbol: "GLS",
      uri: "https://example.com/glass.json",
      quote: SYSTEM,
      amount: LAUNCH_LAMPORTS,
      minTokens: quote.outputs.minTokens,
    },
  };
  const plan = { spec: "intents@1", kind: "plan", intents: [launch] };

  const landed = await relayedMlDsaFlow({ verifier, owner, payer, wallet, plan, newKeys: [mint] });
  expect(
    (await tokenBalance(wallet.systemWallet, mint.address)) >= BigInt(quote.outputs.minTokens),
    "the wallet holds at least the quoted amount of the launched coin"
  );

  return landed;
}

/// Sends PYUSD through Kora. Its mint has a transfer hook authority, which can change the hook.
async function relayedPyusdSend({ owner, payer, wallet }) {
  const to = (await textSigner()).address;
  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  await rpc("surfnet_setTokenAccount", [wallet.systemWallet, PYUSD, { amount: 5_000_000 }, TOKEN_2022]);
  const send = {
    interface: "solana.org/token.transfer@^1",
    implementation: "solana.org/token2022.transfer.withTransferFee@^1",
    inputs: { from: wallet.systemWallet, to, mint: PYUSD, amount: "1000000" },
  };
  const plan = { spec: "intents@1", kind: "plan", intents: [send] };

  const landed = await relayedMlDsaFlow({ verifier, owner, payer, wallet, plan, newKeys: [] });
  expect((await tokenBalance(to, PYUSD)) === 1_000_000n, "the recipient holds 1 PYUSD");

  return landed;
}

/// The new key signs a test message, and the script verifies it before the migration, as the
/// wallet does. Without the check, a Migrate could name a key that cannot sign.
async function signsTestMessage(newOwner) {
  const message = new TextEncoder().encode("Rotation test: this key can sign. The message moves nothing.");
  const signature = await newOwner.sign(message);
  const key = createPublicKey({
    key: Buffer.concat([ED25519_SPKI_PREFIX, fromBase58(newOwner.address)]),
    format: "der",
    type: "spki",
  });
  expect(verify(null, message, key, signature), "the new key signs the test message");
}

/// The owner rotates an open wallet to a new Ed25519 key with a Migrate, then the new key sends from
/// it. Discovery lists the wallet for the new key only, because the account's key is now the new one.
async function migrateWallet(payer) {
  const [owner, newOwner] = [await textSigner(), await textSigner()];
  await fund(owner.address, OWNER_FUNDS);
  const created = await createOwn(owner, payer, 0);
  await signsTestMessage(newOwner);

  const migrate = {
    interface: "solana.org/vector.migrate@^2",
    implementation: "solana.org/vector.account.migrateOwn@^1",
    inputs: {
      vector: created.wallet,
      verifier: ED25519_VERIFIER,
      key: newOwner.address,
      walletIndex: "0",
    },
  };
  const plan = {
    spec: "intents@1",
    kind: "plan",
    intents: [migrate],
    payers: { fee: payer.address },
  };
  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet: created.wallet, plan, relay: false });
  expect(prepared.signer === owner.address, "the current owner signs the Migrate");
  console.log(prepared.text);

  const signature = Buffer.from(await owner.sign(new TextEncoder().encode(prepared.text))).toString("base64");
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", { preview: prepared.preview, signature });
  console.log(`migrate the wallet to ${newOwner.address}: ${await landSubmitted(submitted, payer)}`);

  const discover = async (who) =>
    (await call(SERVICE, "/v1/vector-wallets/discover", {
      owner: who.address,
      scheme: "ed25519",
      through: 9,
      wallets: [created.wallet],
    })).wallets;
  const moved = (await discover(newOwner)).find((found) => found.address === created.wallet);
  expect(moved?.migrated === true, "discover lists the migrated wallet for the new key");
  expect((await discover(owner)).length === 0, "discover no longer lists the wallet for the old key");

  const sent = await transfer({ owner: newOwner, payer, wallet: created, relay: false });
  console.log(`send from the migrated wallet with the new key: ${sent}`);
}

/// The owner signs the text of `intent` for `wallet`, and the fee payer lands it.
async function runIntent({ owner, payer, wallet, intent }) {
  const plan = { spec: "intents@1", kind: "plan", intents: [intent], payers: { fee: payer.address } };
  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet: wallet.wallet, plan, relay: false });
  console.log(prepared.text);

  const signature = Buffer.from(await owner.sign(new TextEncoder().encode(prepared.text))).toString("base64");
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", { preview: prepared.preview, signature });

  return landSubmitted(submitted, payer);
}

/// The new scope defaults allow only solana.org, so an action of another organization first needs one
/// signed widen that allows that organization.
async function allowOrganization({ owner, payer, wallet, organization }) {
  const scope = await ownScopeAddress(wallet.systemWallet);
  const widen = {
    interface: "solana.org/scope.widen@^1",
    implementation: "solana.org/intents.scope.widen@^1",
    inputs: { authority: wallet.systemWallet, scope, entries: [`org:${organization}`], maxRent: SCOPE_RENT_CAP },
  };
  const plan = { spec: "intents@1", kind: "plan", intents: [widen], payers: { fee: payer.address } };
  await signedEdit({ owner, payer, wallet, plan, label: `allow ${organization} in the own scope ${scope}` });
  expect((await readScope(scope)).rules.includes(`org:${organization}`), `the own scope allows ${organization}`);
}

/// A new wallet has its own scope. The owner widens it with a `scope.widen` that the wallet's system
/// wallet signs as the scope's authority, with no Migrate. The scope then holds the new entry, and a
/// transfer lands under it.
async function widenWallet(owner, payer) {
  const created = await createOwn(owner, payer, 2);
  const widen = {
    interface: "solana.org/scope.widen@^1",
    implementation: "solana.org/intents.scope.widen@^1",
    inputs: {
      authority: created.systemWallet,
      scope: created.scope,
      entries: ["org:ore.com"],
      maxRent: SCOPE_RENT_CAP,
    },
  };
  const plan = { spec: "intents@1", kind: "plan", intents: [widen], payers: { fee: payer.address } };
  await signedEdit({ owner, payer, wallet: created, plan, label: `widen the own scope ${created.scope}` });
  await expectScope(created, [...SCOPE_DEFAULT_RULES, "org:ore.com"], "the scope holds the added entry");

  console.log(`send under the widened scope: ${await transfer({ owner, payer, wallet: created, relay: false })}`);
}

/// A wallet with custom entries: the create, then one text that opens the bunker and edits the own
/// scope. The scope then holds exactly the custom entries.
async function customEntriesWallet(owner, payer) {
  const created = await createOwn(owner, payer, 3, { entries: ["org:solana.org", "org:ore.com"], name: "Savings" });
  console.log(`send under the custom entries: ${await transfer({ owner, payer, wallet: created, relay: false })}`);
}

/// A wallet with custom entries through Kora: the open step and the widen run as one flow that pays the
/// relay fee once, after its last step. The only default, `org:solana.org`, permits the widen, so the
/// entries keep it.
async function relayedCustomEntriesWallet(owner, payer) {
  const created = await createOwn(owner, payer, 6, { entries: ["org:solana.org", "org:ore.com"], relay: true });
  console.log(`send after the relayed open: ${await transfer({ owner, payer, wallet: created, relay: true })}`);
}

/// A create that follows no scope account is refused. A wallet follows an existing shared scope
/// with its first text, leaves it, and joins it again, each with a signed follow. A relayed cancel
/// is a fee-only execute, which the shared scope's guard counts.
async function sharedScopeWallets(owner, payer, shared) {
  const missing = await call(SERVICE, "/v1/vector-wallets/create", {
    owner: owner.address,
    payer: payer.address,
    index: 4,
    follows: (await textSigner()).address,
  }).then(
    () => null,
    (error) => error.message
  );
  expect(missing?.includes("does not exist"), "a create that follows a missing scope is refused");

  const created = await call(SERVICE, "/v1/vector-wallets/create", {
    owner: owner.address,
    payer: payer.address,
    index: 4,
    follows: shared.scope,
  });
  expect(created.scope === (await ownScopeAddress(created.systemWallet)), "a create that follows a scope makes an own scope");
  await expectReviewedCreate(created, { owner, payer, index: 4, followed: shared.scope });
  console.log(`create the wallet ${created.wallet}: ${await land(created.messages[0], payer)}`);
  await fund(created.systemWallet, WALLET_FUNDS);
  await followScope(owner, payer, created, shared.scope);
  await listed(owner, created);
  console.log(`relayed cancel under the shared scope: ${await cancelUnsent({ owner, payer, wallet: created, relay: true })}`);

  await followScope(owner, payer, created, null);
  await followScope(owner, payer, created, shared.scope);
  await followScope(owner, payer, created, null);
  await editScope(owner, payer, created);
}

/// The registry account of the own scope of the wallet whose system wallet is `system`.
async function ownScopeAddress(system) {
  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );

  return verifier.programAddress(REGISTRY, [Buffer.from("scope"), fromBase58(system)]);
}

/// The owner signs a follow of `follows`, or a leave with `null`. The service refuses a follow of an
/// address that is not a registry scope.
async function followScope(owner, payer, wallet, follows) {
  const authority = wallet.systemWallet;
  const scope = await ownScopeAddress(authority);
  const plan = (followed) => ({
    spec: "intents@1",
    kind: "plan",
    intents: [
      {
        interface: "solana.org/scope.follow@^1",
        implementation: "solana.org/intents.scope.follow@^1",
        inputs: { authority, scope, ...(followed === null ? {} : { follows: followed }) },
      },
    ],
    payers: { fee: payer.address },
  });
  if (follows !== null) {
    const notScope = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet: wallet.wallet, plan: plan(owner.address), relay: false })
      .then(() => null, (error) => error.message);
    expect(notScope !== null, "a follow of an account that is not a scope is refused");
  }

  const label = follows === null ? "leave the followed scope" : `follow the shared scope ${follows}`;
  await signedEdit({ owner, payer, wallet, plan: plan(follows), label });
  expect((await readScope(scope)).follows === follows, `the own scope follows ${follows ?? "no scope"}`);
}

/// Scope action: edit. A widen and a new maximum message age are one flow with one text, first with
/// the external fee payer, then through Kora. A narrow follows in its own text. The registry returns
/// at most 1,024 bytes of text, and a relayed flow of five changes is longer.
async function editScope(owner, payer, wallet) {
  const authority = wallet.systemWallet;
  const scope = await ownScopeAddress(authority);
  const widenAndAge = (rule, seconds) => [
    { interface: "solana.org/scope.widen@^1", implementation: "solana.org/intents.scope.widen@^1", inputs: { authority, scope, entries: [rule], maxRent: SCOPE_RENT_CAP } },
    { interface: "solana.org/scope.setMaxMessageAge@^1", implementation: "solana.org/intents.scope.setMaxMessageAge@^1", inputs: { authority, scope, seconds } },
  ];
  const narrow = (remove) => ({
    spec: "intents@1",
    kind: "plan",
    intents: [{ interface: "solana.org/scope.narrow@^1", implementation: "solana.org/intents.scope.narrow@^1", inputs: { authority, scope, remove: [remove] } }],
    payers: { fee: payer.address },
  });
  const maximumAge = async () => (await readScope(scope)).maximumAge;

  const direct = { spec: "intents@1", kind: "plan", intents: widenAndAge("org:ore.com", "200"), payers: { fee: payer.address } };
  await signedEdit({ owner, payer, wallet, plan: direct, label: "edit the own scope: widen, set the age" });
  const edited = await readScope(scope);
  expect(edited.rules.join() === "org:ore.com,org:solana.org", `the scope holds the edited rules: ${edited.rules.join(", ")}`);
  expect((await maximumAge()) === 200, "the scope holds the new maximum message age");

  const [, laterAge] = widenAndAge("org:chewing.glass", "260");
  const [, lastAge] = widenAndAge("org:chewing.glass", "270");
  const fiveChanges = {
    spec: "intents@1",
    kind: "plan",
    intents: [...widenAndAge("org:chewing.glass", "250"), ...narrow("org:ore.com").intents, laterAge, lastAge],
  };
  const tooLong = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet: wallet.wallet, plan: fiveChanges, relay: true })
    .then(() => null, (error) => error.message);
  expect(tooLong?.includes("the registry returns at most 1024") === true, `the relayed flow of five changes is too long (${tooLong})`);

  const relayed = { spec: "intents@1", kind: "plan", intents: widenAndAge("org:chewing.glass", "250") };
  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet: wallet.wallet, plan: relayed, relay: true });
  console.log(prepared.text);
  expect(prepared.text.match(/^Relay: /gm)?.length === 1, "the flow text states the relay fee once");

  const signature = Buffer.from(await owner.sign(new TextEncoder().encode(prepared.text))).toString("base64");
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", { preview: prepared.preview, signature });
  console.log(`edit the own scope through Kora: ${await confirmed(submitted.signature)}`);
  await signedEdit({ owner, payer, wallet, plan: narrow("org:ore.com"), label: "narrow the own scope" });
  expect((await readScope(scope)).rules.join() === "org:chewing.glass,org:solana.org", "the relayed edit changed the rules");
  expect((await maximumAge()) === 250, "the relayed edit changed the maximum message age");
}

/// The setup creates a shared scope that the owner's key governs, and a wallet with its own scope.
/// The wallet's first text follows the shared scope.
async function scopedWallet(owner, payer) {
  const body = {
    owner: owner.address,
    scopeIndex: 0,
    walletIndex: 0,
    rules: ["org:solana.org"],
    guardLamports: GUARD_CAP_LAMPORTS,
  };
  const setup = await call(SERVICE, "/v1/vector-wallets/setup", body);
  await expectReviewedSetup(setup, body);

  for (const message of setup.messages) {
    console.log(`setup the scoped wallet ${setup.wallet}: ${await land(message, owner)}`);
  }

  await fund(setup.systemWallet, WALLET_FUNDS);
  await followScope(owner, payer, setup, setup.scope);
  await listed(owner, setup);
  console.log(`the owner holds ${await balance(owner.address)} lamports after the setup`);

  console.log(
    `send from the scoped wallet: ${await transfer({ owner, payer, wallet: setup, relay: false })}`
  );
  console.log(`change the scope: ${await changeScope(owner, payer, setup)}`);

  return setup;
}

/// Signs a legacy or v1 message with each signer that its header lists, sends it, and waits.
async function landSigned(message, signers) {
  return confirmed(await sendSigned(rpc, message, signers));
}

/// The owner signs the text of a Token-2022 mint with metadata whose key the script generated. The
/// page reviews the text, and the verifier approves the submitted transaction as the reviewed one
/// with the owner's signature. Only then the new key signs, and Kora sends the transaction through
/// `/v1/vector-wallets/relay`. The relay admits no priority fee and one signer beside Kora.
async function createWithNewKey(owner, payer) {
  const verifier = await Verifier.load(
    readFileSync(new URL("../packages/intents-verifier/wasm/verifier.wasm", import.meta.url))
  );
  const created = await call(SERVICE, "/v1/vector-wallets/create", {
    owner: owner.address,
    payer: payer.address,
    index: 1,
  });
  console.log(`create the wallet ${created.wallet}: ${await land(created.messages[0], payer)}`);
  await fund(created.systemWallet, WALLET_FUNDS);

  const { mint, plan } = await mintPlan(created.systemWallet);
  await expectRelayRefusesPriorityFee(created.wallet, plan);

  const prepared = await call(SERVICE, "/v1/vector-wallets/prepare", { wallet: created.wallet, plan, relay: true });
  expect(SOL_LINE("Relay", prepared.text)?.[1] === "0.00001", "the relay fee pays for the signatures of Kora and the mint");
  const review = { cluster: DEVNET ? "devnet" : "localnet", wallet: created.wallet, signer: owner.address, plan, relay: true };
  const reviewed = await verifier.reviewVectorText({ ...review, text: prepared.text, message: prepared.message }, RPC);
  console.log(reviewed.text);

  const signature = await owner.sign(new TextEncoder().encode(reviewed.text));
  const body = { preview: prepared.preview, signature: Buffer.from(signature).toString("base64") };
  const submitted = await call(SERVICE, "/v1/vector-wallets/submit", body);
  expect(submitted.coSigners.join() === mint.address, "the mint's key signs beside Kora");
  expect(submitted.coSigners.length === 1 && submitted.signature === undefined, "the relay sends nothing before the key signs");

  const message = Buffer.from(submitted.messageBytes, "base64");
  const approval = {
    cluster: review.cluster,
    wallet: created.wallet,
    commitment: reviewed.commitment,
    signature: base58(signature),
  };
  const tampered = Uint8Array.from(message);
  tampered[tampered.length - 1] ^= 1;
  const refused = await verifier.approveVectorRelay(tampered, RPC, approval).then(
    () => false,
    () => true
  );
  expect(refused, "the page refuses a transaction that differs from the reviewed one");

  const approved = await verifier.approveVectorRelay(message, RPC, approval);
  const signatures = [{ address: mint.address, signature: base58(await mint.sign(approved)) }];
  const relayed = await call(SERVICE, "/v1/vector-wallets/relay", {
    messageBytes: submitted.messageBytes,
    signatures,
  });
  const landed = await confirmed(relayed.signature);
  console.log(`mint with metadata landed through Kora: ${landed}`);
  const account = await rpc("getAccountInfo", [mint.address, { encoding: "base64", commitment: "confirmed" }]);
  expect(account.value?.owner === TOKEN_2022, "the new mint exists and Token-2022 owns it");
  expect((await landedVersion(landed)) === 1, "the mint lands as v1");
  console.log(`the v1 message holds ${message.length} bytes`);

  return { landed, wallet: created, mint: mint.address };
}

/// The multisig's last transaction index, after its discriminator, create key, config authority,
/// threshold, and time lock.
async function lastIndex(multisig) {
  const account = await rpc("getAccountInfo", [multisig, { encoding: "base64", commitment: "confirmed" }]);

  return Buffer.from(account.value.data[0], "base64").readBigUInt64LE(8 + 32 + 32 + 2 + 4);
}

/// A multisig of a new keypair and the wallet's system wallet, with a threshold of 1. The CLI reads
/// the RPC from its environment, so its arguments never hold the RPC's key. The keypair pays the
/// CLI's builder simulations, whose 10,240-byte scratch account needs about 0.072 SOL of rent.
async function createMultisig(wallet) {
  const folder = `${process.env.E2E_OUT ?? new URL("../target/vector-e2e", import.meta.url).pathname}/wallets/`;
  mkdirSync(folder, { recursive: true });
  const creator = keypair(folder, `multisig-creator-${Date.now()}`);
  await confirmedFunding(creator.address, MULTISIG_CREATOR_FUNDS);

  const cli = new URL("../target/debug/intents", import.meta.url).pathname;
  const created = execFileSync(cli, ["multisig-create", "--keypair", creator.path, "--member", wallet.systemWallet], {
    cwd: new URL("..", import.meta.url).pathname,
    encoding: "utf8",
    env: { ...process.env, RPC_URL: RPC },
    stdio: ["ignore", "pipe", "pipe"],
  });
  const multisig = created.match(/multisig (\S+)/)?.[1];
  const vault = created.match(/vault (\S+)/)?.[1];
  if (multisig === undefined || vault === undefined) throw new Error("multisig-create named no multisig");
  await confirmed(created.match(/signature (\S+)/)?.[1] ?? "");

  return { multisig, vault };
}

/// Funds `address` and waits until the funding confirms.
async function confirmedFunding(address, lamports) {
  const sent = await fund(address, lamports);
  if (DEVNET) await confirmed(sent);
  else await pause(600);
}

const VOTE_MAJORS = { approve: 2, execute: 4 };

/// A vote on the stored transaction of `voter`, which the service reads from its check.
const vote = (verb, voter) => ({
  interface: `solana.org/multisig.${verb}@^${VOTE_MAJORS[verb]}`,
  implementation: `solana.org/squads.v4.${verb}@^${VOTE_MAJORS[verb]}`,
  inputs: voter,
});

/// The wallet's system wallet, a member, proposes `transaction` from the vault and approves it. The
/// proposal states the rent that `POST /v1/proposals/rent` measures, as the wallet page does. That
/// measure simulates the transaction from the vault, which may hold no SOL. Answers the voter.
async function proposeAndApprove({ owner, payer, wallet, multisig, transaction }) {
  const rentCap = (await call(SERVICE, "/v1/proposals/rent", { multisig, transaction })).rentCap;
  const index = ((await lastIndex(multisig)) + 1n).toString();
  const voter = { member: wallet.systemWallet, multisig, transactionIndex: index };
  const proposal = {
    interface: "solana.org/multisig.propose@^1",
    implementation: "solana.org/squads.v4.propose@^1",
    inputs: { ...voter, transaction, ...(rentCap === "0" ? {} : { rentCap }) },
  };

  console.log(`  propose tx ${index}: ${await runIntent({ owner, payer, wallet, intent: proposal })}`);
  console.log(`  approve tx ${index}: ${await runIntent({ owner, payer, wallet, intent: vote("approve", voter) })}`);

  return voter;
}

/// Sends from a multisig's vault. A Token-2022 send is proposed and approved while the vault holds
/// no SOL. The stored `execute` pays the rent of the recipient's token account from the vault, so the
/// vault gets SOL before the send executes. A SOL send then runs to its execution.
/// The wallet's system wallet is the member that proposes, approves and executes each send.
async function multisigSends({ owner, payer, wallet, mint }) {
  await confirmedFunding(wallet.systemWallet, MEMBER_FUNDS);
  const { multisig, vault } = await createMultisig(wallet);
  console.log(`multisig ${multisig}, its vault ${vault}, the member ${wallet.systemWallet}`);

  const token = (from, to, amount) => ({
    interface: "solana.org/token.transfer@^1",
    implementation: "solana.org/token2022.transfer@^1",
    inputs: { from, to, mint, amount: String(amount) },
  });
  console.log(`fund the vault with the token: ${await runIntent({ owner, payer, wallet, intent: token(wallet.systemWallet, vault, 100) })}`);
  expect((await balance(vault)) === 0n, "the vault holds no SOL");

  const tokenVoter = await proposeAndApprove({ owner, payer, wallet, multisig, transaction: token(vault, wallet.systemWallet, 10) });
  console.log(`multisig Token-2022 proposal ${tokenVoter.transactionIndex} approved`);

  const fundVault = transferIntent(wallet.systemWallet, vault);
  fundVault.inputs.amount = String(VAULT_FUNDS);
  console.log(`fund the vault with SOL: ${await runIntent({ owner, payer, wallet, intent: fundVault })}`);

  console.log(`multisig Token-2022 send: ${await runIntent({ owner, payer, wallet, intent: vote("execute", tokenVoter) })}`);
  expect((await tokenBalance(vault, mint)) === 90n, "the vault holds 90 of the token after the send");

  const to = (await textSigner()).address;
  const solVoter = await proposeAndApprove({ owner, payer, wallet, multisig, transaction: transferIntent(vault, to) });
  const solSend = await runIntent({ owner, payer, wallet, intent: vote("execute", solVoter) });
  console.log(`multisig SOL send: ${solSend}`);
  expect((await balance(to)) === BigInt(SENT_LAMPORTS), `the recipient holds ${SENT_LAMPORTS} lamports`);
}

if (!DEVNET) await startSurfnetStack();

const [owner, payer] = [await textSigner(), await textSigner()];
await fund(owner.address, OWNER_FUNDS);
await fund(payer.address, PAYER_FUNDS);
console.log(`owner ${owner.address}\npayer ${payer.address}`);

try {
  await openWallet(owner, payer);
  const minted = await createWithNewKey(owner, payer);
  console.log(`create a mint with a generated key: ${minted.landed}`);
  await multisigSends({ owner, payer, ...minted });
  await widenWallet(owner, payer);
  await customEntriesWallet(owner, payer);
  await relayedCustomEntriesWallet(owner, payer);
  await sharedScopeWallets(owner, payer, await scopedWallet(owner, payer));
  await mlDsaWallet(payer);
  await migrateWallet(payer);
} catch (error) {
  throw new Error(redact(error.message));
}

console.log("done");
process.exit(0);
