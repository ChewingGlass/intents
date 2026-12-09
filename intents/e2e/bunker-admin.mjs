// The bunker's admin intents on the playground's surfnet, other than the owner's rotation
// (`bunker-rotation.mjs`) and the message age (`bunker-expiry.mjs`). The owner signs each text,
// a vault of the bunker signs the admin call, and the treasury pays. Run it with
// `e2e/run-all.sh bunker-admin.mjs`, or after `just playground-kora`:
//
//   node e2e/bunker-admin.mjs [rpc]
//
// Vault 0 adds vault 1, which then runs its own texts. Then the owner scopes the bunker, widens the
// scope and narrows it again.

import { readFileSync } from "node:fs";

import {
  LOCAL_WALLET,
  SYSTEM,
  bookOf,
  bunkerPlan,
  call,
  expect,
  landBunkerText,
  openBunkerWithLocalPayer,
  poll,
  rpcClient,
  signBunkerText,
  textSigner,
} from "./surfnet.mjs";

const RPC = process.argv[2] ?? "http://127.0.0.1:8899";
const SERVICE = "http://127.0.0.1:8787";
const idl = JSON.parse(readFileSync(new URL("../programs/target/idl/bunker.json", import.meta.url), "utf8"));
const errorCode = (name) => `0x${idl.errors.find((error) => error.name === name).code.toString(16)}`;
/// An execute's data holds its discriminator, then the index of the vault that runs it.
const VAULT_INDEX_AT = 8;
const VAULT_ACCOUNT = 1;
/// The bunker's inner intent refuses the book of another vault (`InnerError::WrongBook`, 7006).
const WRONG_BOOK = "0x1b5e";
const TRANSFER_RULE = "interface:chewing.glass/token.transfer@^1";
const LABELS_RULE = "interface:chewing.glass/labels.add@^1";
const WIDEN_RULE = "impl:bunker/bunker.scope.widen@1.0.0";
const NARROW_RULE = "impl:bunker/bunker.scope.narrow@1.0.0";
/// The most rent that a widen lets the vault pay, the default of `bunker/scope.widen`.
const WIDEN_RENT = "71270400";
const rpc = rpcClient(RPC);

const { wallets } = await call(LOCAL_WALLET, "/wallets");
const payer = wallets.find((wallet) => wallet.name === "treasury").address;
const bob = wallets.find((wallet) => wallet.name === "bob").address;
const owner = await textSigner();
const bunker = await openBunkerWithLocalPayer(SERVICE, owner);
const read = (index = 0) => call(SERVICE, `/v1/bunkers/${bunker.bunker}?vault=${index}`);
/// The read of vault `index` once `done` accepts it, else as it is after 40 reads. The service can
/// serve an account as it was for a moment after a text lands.
const readUntil = async (done, index = 0) =>
  (await poll(() => read(index), done, { attempts: 40, intervalMs: 100 })) ?? read(index);
await rpc("surfnet_setAccount", [bunker.vault, { lamports: 1_000_000_000 }]);
console.log(`bunker ${bunker.bunker}, vault 0 ${bunker.vault}`);

/// A plan of one intent from `vault`.
const plan = (vault, intent) => bunkerPlan(vault, [intent], { feePayer: payer });

const sendSol = (vault, lamports = 1_000_000) =>
  plan(vault, {
    interface: "chewing.glass/token.transfer@^1",
    implementation: "chewing.glass/system.token.transfer@^1",
    inputs: { from: vault, to: bob, mint: SYSTEM, amount: String(lamports) },
  });

const addLabel = (vault) =>
  plan(vault, {
    interface: "chewing.glass/labels.add@^1",
    implementation: "chewing.glass/sdp.labels.add@^1",
    inputs: { owner: vault, addresses: [bob], labels: ["Bob"], kinds: ["wallet"] },
  });

const admin = (name, inputs) => {
  const [subject, action] = name.split(".");

  return plan(bunker.vault, { interface: `bunker/${name}@^1`, implementation: `bunker/bunker.${subject}.${action}@^1`, inputs });
};

const run = async (request) => {
  const signed = await signBunkerText(SERVICE, request, owner);
  await landBunkerText(SERVICE, signed);

  return signed.text;
};

/// The local wallet sends the text that `signBunkerText` signed, after `edit` changes its execute
/// and its call as a lying service could.
async function deliver({ started, signature }, edit) {
  const [step] = started.next.steps;
  const progress = structuredClone(started.progress);
  const planned = progress.steps[step.name].attempt.value.call;
  edit(planned.instructions.at(-1), planned);
  const answer = await call(SERVICE, "/v1/intents/continue", { progress, signatures: [signature] });

  return call(LOCAL_WALLET, "/send", { message: answer.next.steps[0].transaction.messageBytes, presigned: [] });
}

const refusal = (work) => work.then(() => "", (error) => error.message);
const lamports = async (address) => BigInt((await rpc("getBalance", [address])).value);

console.log("vault 0 adds vault 1");
const before = await read(1);
expect(!before.walletRegistered, "vault 1 has no wallet lookup before vault.add");
await rpc("surfnet_setAccount", [before.vault, { lamports: 1_000_000_000 }]);
const added = await run(admin("vault.add", { vault: bunker.vault, index: "1", maxRent: "4000000" }));
console.log(`  text: ${added}`);
expect(added.includes(`add vault 1 at ${before.vault} to bunker of "Vault 0"`), "the text names the new vault and its address");
const vault1 = await readUntil((state) => state.walletRegistered, 1);
expect(vault1.walletRegistered && vault1.vaultIndex === 1 && vault1.vault === before.vault, "vault.add writes vault 1's wallet lookup");
expect(vault1.vault !== bunker.vault && vault1.owner === owner.address, "vault 1 is a new address of the same bunker and owner");
const book = await bookOf(SERVICE, vault1.vault, 1);
expect(book.entries.some((entry) => entry.address === vault1.vault && entry.label === "Vault 1"), "vault.add labels the new vault Vault 1 in its own book");
const again = await refusal(run(admin("vault.add", { vault: bunker.vault, index: "1", maxRent: "4000000" })));
expect(again !== "", "vault.add refuses a vault that exists");

console.log("vault 1 runs its own texts, and no text of vault 0");
const bobBefore = await lamports(bob);
const fromVault1 = await run(sendSol(vault1.vault));
expect(fromVault1.includes("Vault: 1"), "the text of vault 1 names vault 1 in its suffix");
expect((await lamports(bob)) - bobBefore === 1_000_000n, "vault 1 sends SOL by its own text");

const forVault0 = await signBunkerText(SERVICE, sendSol(bunker.vault), owner);
expect(forVault0.text.includes("Vault: 0"), "the text of vault 0 names vault 0 in its suffix");
const moved = await refusal(deliver(forVault0, (execute) => {
  const data = Buffer.from(execute.data, "base64");
  data[VAULT_INDEX_AT] = 1;
  execute.data = data.toString("base64");
  execute.accounts[VAULT_ACCOUNT].address = vault1.vault;
}));
expect(moved.includes(WRONG_BOOK), "the bunker refuses vault 0's text from vault 1, whose book is another");

const fromVault1Text = await signBunkerText(SERVICE, sendSol(vault1.vault), owner);
const namesVault0 = fromVault1Text.text.replace("\nVault: 1\n", "\nVault: 0\n");
const renamed = { ...fromVault1Text, text: namesVault0, signature: await owner.signText(namesVault0) };
const suffixed = await refusal(deliver(renamed, (_execute, planned) => {
  planned.text = namesVault0;
}));
expect(suffixed.includes(errorCode("WrongSignature")), "a text whose suffix names vault 0 fails with WrongSignature from vault 1");

console.log("the owner scopes the bunker to transfers and its own scope changes");
expect(bunker.scope.mode === "open", "a new bunker's scope is open");
await run(admin("scope.widen", { vault: bunker.vault, add: [TRANSFER_RULE, WIDEN_RULE, NARROW_RULE], mode: "open", maxRent: WIDEN_RENT }));
await run(admin("scope.narrow", { vault: bunker.vault, remove: [], mode: "scoped" }));
const { scope: scoped } = await readUntil((state) => state.scope.mode === "scoped");
expect(scoped.mode === "scoped", "scope.narrow makes the open bunker scoped");
expect([TRANSFER_RULE, WIDEN_RULE, NARROW_RULE].every((rule) => scoped.entries.some((entry) => entry.name === rule)), "the scope holds the rules that scope.widen added");
const outside = await refusal(run(addLabel(bunker.vault)));
expect(outside.includes(errorCode("OutOfScope")), "the scope refuses labels.add");
expect((await run(sendSol(bunker.vault))).includes("transfer"), "the scope permits a transfer");

console.log("the owner widens the scope to labels, and narrows it again");
await run(admin("scope.widen", { vault: bunker.vault, add: [LABELS_RULE], mode: "scoped", maxRent: WIDEN_RENT }));
const holdsLabels = (state) => state.scope.entries.some((entry) => entry.name === LABELS_RULE);
expect(holdsLabels(await readUntil(holdsLabels)), "scope.widen adds the labels rule");
await run(addLabel(bunker.vault));
expect((await bookOf(SERVICE, bunker.vault, 2)).entries.some((entry) => entry.label === "Bob"), "the widened scope permits labels.add");
await run(admin("scope.narrow", { vault: bunker.vault, remove: [LABELS_RULE], mode: "scoped" }));
expect(!holdsLabels(await readUntil((state) => !holdsLabels(state))), "scope.narrow removes the labels rule");
expect((await refusal(run(addLabel(bunker.vault)))).includes(errorCode("OutOfScope")), "the narrowed scope refuses labels.add again");
const reopened = await refusal(run(admin("scope.narrow", { vault: bunker.vault, remove: [], mode: "open" })));
expect(reopened.includes(errorCode("WrongScopeDirection")), "scope.narrow cannot make a scoped bunker open");
await run(admin("scope.widen", { vault: bunker.vault, add: [], mode: "open", maxRent: WIDEN_RENT }));
expect((await readUntil((state) => state.scope.mode === "open")).scope.mode === "open", "scope.widen makes the scoped bunker open");
