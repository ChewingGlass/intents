import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { Verifier, VerifyError } from "#/index";
import { SigningAccounts } from "#/signing-rpc";

const PRIMARY = "https://first.example/";
const SECONDARY = "https://second.example/";
const SOURCES = { primary: PRIMARY, secondary: SECONDARY };
const GENESIS = "1".repeat(32);
const ACCOUNT = {
  owner: "11111111111111111111111111111111",
  lamports: 1,
  data: ["AA==", "base64"],
};

interface RpcReply {
  cluster?: string;
  account?: typeof ACCOUNT | null;
  status?: number;
  rawLamports?: bigint;
}

function reply(init: RequestInit | undefined, answer: RpcReply): Response {
  const request: unknown = JSON.parse(String(init?.body));
  assert.ok(typeof request === "object" && request !== null && "method" in request);

  if (request.method === "getGenesisHash")
    return Response.json({ result: answer.cluster ?? GENESIS });

  assert.equal(request.method, "getMultipleAccounts");
  assert.deepEqual(Reflect.get(request, "params"), [
    ["address"],
    { encoding: "base64", commitment: "confirmed" },
  ]);

  const account = answer.account === undefined ? ACCOUNT : answer.account;
  const body = JSON.stringify({ result: { value: [account] } });
  const response =
    answer.rawLamports === undefined
      ? body
      : body.replace('"lamports":1', `"lamports":${answer.rawLamports}`);

  return new Response(response, { status: answer.status ?? 200 });
}

test("the signing reader returns accounts that both providers confirm", async (context) => {
  const fetch = context.mock.method(
    globalThis,
    "fetch",
    async (_source: string, init?: RequestInit) => reply(init, {})
  );
  const accounts = await SigningAccounts.open(SOURCES);

  assert.deepEqual(await accounts.read(["address"]), [
    { owner: ACCOUNT.owner, lamports: 1n, data: Uint8Array.of(0) },
  ]);
  assert.deepEqual(
    fetch.mock.calls.map((call) => call.arguments[0]),
    [PRIMARY, SECONDARY, PRIMARY, SECONDARY]
  );
});

test("a failed or different read from either provider refuses signing", async (context) => {
  const cases: { answer: RpcReply; code: string }[] = [
    { answer: { account: { ...ACCOUNT, data: ["AQ==", "base64"] } }, code: "rpcMismatch" },
    { answer: { account: { ...ACCOUNT, lamports: 2 } }, code: "rpcMismatch" },
    { answer: { account: { ...ACCOUNT, owner: "another" } }, code: "rpcMismatch" },
    { answer: { account: null }, code: "rpcMismatch" },
    { answer: { status: 503 }, code: "rpc" },
  ];

  for (const { answer, code } of cases) {
    await context.test(code, async (subtest) => {
      subtest.mock.method(globalThis, "fetch", async (source: string, init?: RequestInit) =>
        reply(init, source === PRIMARY ? {} : answer)
      );
      const accounts = await SigningAccounts.open(SOURCES);

      await assert.rejects(accounts.read(["address"]), hasCode(code));
    });
  }
});

test("the signing reader requires distinct providers that serve the same cluster", async (context) => {
  context.mock.method(globalThis, "fetch", async (source: string, init?: RequestInit) =>
    reply(init, source === PRIMARY ? {} : { cluster: "2".repeat(43) })
  );

  await assert.rejects(SigningAccounts.open(SOURCES), hasCode("rpcMismatch"));
  await assert.rejects(
    SigningAccounts.open({ primary: PRIMARY, secondary: "https://FIRST.example.:1234/other" }),
    hasCode("rpcSources")
  );
  assert.ok(await SigningAccounts.open("http://127.0.0.1:8899"));
});

test("the signing reader compares large balances without rounding", async (context) => {
  const amount = 2n ** 53n;
  context.mock.method(globalThis, "fetch", async (source: string, init?: RequestInit) =>
    reply(init, { rawLamports: source === PRIMARY ? amount : amount + 1n })
  );
  const accounts = await SigningAccounts.open(SOURCES);

  await assert.rejects(accounts.read(["address"]), hasCode("rpcMismatch"));
});

test("one loopback endpoint cannot approve a transaction on mainnet", async (context) => {
  // biome-ignore lint/security/noSecrets: The value is mainnet's public genesis hash.
  const cluster = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
  context.mock.method(globalThis, "fetch", async (_source: string, init?: RequestInit) =>
    reply(init, { cluster })
  );

  await assert.rejects(SigningAccounts.open("http://127.0.0.1:8899"), hasCode("rpcSources"));
});

test("one remote provider signs on devnet only", async (context) => {
  // biome-ignore lint/security/noSecrets: The value is devnet's public genesis hash.
  const devnet = "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG";
  context.mock.method(globalThis, "fetch", async (_source: string, init?: RequestInit) =>
    reply(init, { cluster: devnet })
  );
  const accounts = await SigningAccounts.open(PRIMARY);

  assert.deepEqual(await accounts.read(["address"]), [
    { owner: ACCOUNT.owner, lamports: 1n, data: Uint8Array.of(0) },
  ]);
});

test("one remote provider cannot approve a transaction on mainnet", async (context) => {
  // biome-ignore lint/security/noSecrets: The value is mainnet's public genesis hash.
  const cluster = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
  context.mock.method(globalThis, "fetch", async (_source: string, init?: RequestInit) =>
    reply(init, { cluster })
  );

  await assert.rejects(SigningAccounts.open(PRIMARY), hasCode("rpcSources"));
});

test("both remote transaction signing APIs refuse one provider on an unknown cluster", async (context) => {
  context.mock.method(globalThis, "fetch", async (_source: string, init?: RequestInit) =>
    reply(init, {})
  );
  const bytes = await readFile(new URL("../wasm/verifier.wasm", import.meta.url));
  const verifier = await Verifier.load(bytes);
  const message = Uint8Array.of(0);

  await assert.rejects(verifier.verifyMessage(message, "transfer", PRIMARY), hasCode("rpcSources"));
  await assert.rejects(
    verifier.reviewTransaction(
      message,
      { kind: "registry", request: {}, flow: { kind: "complete" } },
      PRIMARY
    ),
    hasCode("rpcSources")
  );
});

function hasCode(code: string) {
  return (error: unknown) => error instanceof VerifyError && error.code === code;
}
