// Wallet policy changes and time-based authorization on a local fork with Kora. The owner changes
// the policy with a `bunker/settings.configure` intent that the vault signs.
import { readFileSync } from "node:fs";
import { allowPlaygroundIntents, call, expect, openBunkerWithLocalPayer, RELAY, rpcClient, SYSTEM, textSigner } from "./surfnet.mjs";

const RPC = process.argv[2] ?? "http://127.0.0.1:8899";
const SERVICE = process.argv[3] ?? "http://127.0.0.1:8787";
const rpc = rpcClient(RPC);
const idl = JSON.parse(readFileSync(new URL("../programs/target/idl/bunker.json", import.meta.url), "utf8"));
const INVALID_WINDOW = `0x${idl.errors.find((error) => error.name === "InvalidWindow").code.toString(16)}`;
const owner = await textSigner();
const recipient = await textSigner();
const bunker = await openBunkerWithLocalPayer(SERVICE, owner);
const metadata = () => call(SERVICE, `/v1/bunkers/${bunker.bunker}`);
await rpc("surfnet_setAccount", [bunker.vault, { lamports: 1_000_000_000 }]);
await rpc("surfnet_setAccount", [recipient.address, { lamports: 1_000_000 }]);
await allowPlaygroundIntents({ service: SERVICE, bunker, owner });
expect(bunker.maxMessageAgeSeconds === 300, "the default lifetime is five minutes");

const request = {
  spec: "sdp-intents@2", kind: "plan", wallet: { address: bunker.vault, type: "bunker" },
  execution: RELAY,
  intents: [{ interface: "chewing.glass/token.transfer@^1", implementation: "chewing.glass/system.token.transfer@^1",
    inputs: { from: bunker.vault, to: recipient.address, mint: SYSTEM, amount: "1000" } }],
};

async function refused(label, work, expected = null) {
  const error = await work().then(() => null, (error) => error);
  expect(error !== null, label);
  if (expected !== null) expect(error.message.includes(expected), `the onchain expiry policy rejects the message: ${error.message}`);
}

const configure = (maxMessageAgeSeconds) => ({
  ...request,
  intents: [{ interface: "bunker/settings.configure@^1", implementation: "bunker/bunker.settings.configure@^1",
    inputs: { vault: bunker.vault, maxMessageAgeSeconds: String(maxMessageAgeSeconds) } }],
});

/// The planned change to `maxMessageAgeSeconds` and its text.
async function prepareSettings(maxMessageAgeSeconds) {
  const started = await call(SERVICE, "/v1/intents", configure(maxMessageAgeSeconds));

  return { started, text: started.next.steps[0].text };
}

/// Kora relays the change that `signer` signed the text `text` of.
async function saveSettings(prepared, { signer = owner, text = prepared.text } = {}) {
  const signature = await signer.signText(text);
  const answer = await call(SERVICE, "/v1/intents/continue", { progress: prepared.started.progress, signatures: [signature] });
  if (answer.next.kind !== "done") throw new Error(`the settings change ended in ${answer.next.kind}`);
}

/// The window line of a bunker text, as `MessageWindow::text` writes it.
function windowLine(from, to) {
  const at = (seconds) => new Date(Number(seconds) * 1000).toISOString().slice(0, 19).split("T");
  const [[fromDate, fromTime], [toDate, toTime]] = [at(from), at(to)];

  return fromDate === toDate
    ? `Valid: ${fromDate} ${fromTime} to ${toTime} UTC`
    : `Valid: ${fromDate} ${fromTime} to ${toDate} ${toTime} UTC`;
}

/// The unsigned execute ends with the issue time, the lane, and the lane's nonce.
const ISSUED_AT_FROM_END = 8 + 1 + 32;

async function transaction(source = request, age = 0) {
  const started = await call(SERVICE, "/v1/intents", source);
  const [step] = started.next.steps;
  const progress = structuredClone(started.progress);
  progress.execution = { type: "wallet" };
  const text = progress.steps[step.name].attempt.value;
  const callData = text.call;
  if (age !== 0) {
    const instruction = callData.instructions.at(-1);
    const bytes = Buffer.from(instruction.data, "base64");
    const at = bytes.length - ISSUED_AT_FROM_END;
    const issuedAt = bytes.readBigUInt64LE(at) - BigInt(age);
    bytes.writeBigUInt64LE(issuedAt, at);
    instruction.data = bytes.toString("base64");
    callData.text = callData.text.replace(/^Valid: .+ UTC$/m, windowLine(issuedAt, text.expiresAt));
  }
  const signature = await owner.signText(callData.text);
  const completed = await call(SERVICE, "/v1/intents/continue", { progress, signatures: [signature] });

  return completed.next.steps[0].transaction;
}

async function simulateDirect(transaction) {
  const apiKey = readFileSync(new URL("../target/playground/kora/api-key", import.meta.url), "utf8").trim();
  const wire = Buffer.concat([Buffer.from(transaction.messageBytes, "base64"), Buffer.alloc(64)]).toString("base64");
  const response = await fetch("http://127.0.0.1:18081", { method: "POST",
    headers: { "content-type": "application/json", "x-api-key": apiKey },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "signTransaction",
      params: { transaction: wire, signer_key: bunker.relay.feePayer } }) });
  const result = await response.json();
  if (result.error) throw new Error(result.error.message);

  return result.result;
}

await refused("a zero lifetime is refused", async () => saveSettings(await prepareSettings(0)));
await refused("requests cannot exceed the default cap", () => call(SERVICE, "/v1/intents",
  { ...request, options: { validForSeconds: 86400 } }));
await refused("the program rejects a signed window above the cap without the gateway", async () =>
  simulateDirect(await transaction(request, 600)), INVALID_WINDOW);
// The bunker allows a start up to CLOCK_SKEW_SECONDS (30) ahead of its clock.
await refused("the program rejects a signed start in the future", async () =>
  simulateDirect(await transaction(request, -120)), INVALID_WINDOW);
const pendingDefault = await transaction();
const day = await prepareSettings(86400);
expect(day.text.includes('of bunker of "Vault 0" to 86400 seconds'), `settings text binds the cap and the vault by its label: ${day.text}`);
await refused("another key cannot change the policy", () => textSigner().then((signer) => saveSettings(day, { signer })));
const hour = await prepareSettings(3600);
await refused("the signature binds the requested policy", () => saveSettings(hour, { text: day.text }));
await saveSettings(day);
expect((await metadata()).maxMessageAgeSeconds === 86400, "the owner sets a 24-hour maximum onchain");
await refused("a settings signature cannot replay", () => saveSettings(day));
await refused("a policy change invalidates pending messages onchain", () => simulateDirect(pendingDefault));

const aged = await transaction({ ...request, options: { validForSeconds: 85000 } }, 600);
await call(SERVICE, "/v1/bunker/relay", { messageBytes: aged.messageBytes });
expect(true, "a message issued ten minutes ago executes under the 24-hour policy");
const pendingDay = await transaction({ ...request, options: { validForSeconds: 86400 } });
await saveSettings(await prepareSettings(300));
expect((await metadata()).maxMessageAgeSeconds === 300, "the owner restores the five-minute cap");
await refused("a shorter policy rejects an old long-lived authorization onchain", () => simulateDirect(pendingDay));
const standard = await transaction();
await call(SERVICE, "/v1/bunker/relay", { messageBytes: standard.messageBytes });
console.log("The configurable expiry policy works with text signatures only.");
