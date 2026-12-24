import { afterEach, describe, expect, it, vi } from "vitest";

import { confirmation, RpcError, rpcCall, sendTransaction } from "#/rpc";

const answer = (body: unknown, status = 200) =>
  Promise.resolve(new Response(JSON.stringify(body), { status }));
const decodeNumber = (result: unknown): number => {
  if (typeof result !== "number") throw new Error("expected a number");

  return result;
};

afterEach(() => vi.unstubAllGlobals());

describe("rpcCall", () => {
  it("decodes the result", async () => {
    vi.stubGlobal("fetch", () => answer({ jsonrpc: "2.0", id: 1, result: 7 }));

    await expect(rpcCall("http://rpc", "getSlot", [], decodeNumber)).resolves.toBe(7);
  });

  it("fails with the message of an error answer", async () => {
    vi.stubGlobal("fetch", () => answer({ error: { code: -32002, message: "simulation failed" } }));

    await expect(rpcCall("http://rpc", "sendTransaction", [], decodeNumber)).rejects.toMatchObject({
      kind: "rpc",
      method: "sendTransaction",
      reason: "simulation failed",
    });
  });

  it("fails on a result of another shape", async () => {
    vi.stubGlobal("fetch", () => answer({ result: "seven" }));

    await expect(rpcCall("http://rpc", "getSlot", [], decodeNumber)).rejects.toMatchObject({
      reason: "unexpected answer: expected a number",
    });
  });

  it("fails on an answer that is not JSON-RPC", async () => {
    vi.stubGlobal("fetch", () => Promise.resolve(new Response("busy", { status: 502 })));

    await expect(rpcCall("http://rpc", "getSlot", [], decodeNumber)).rejects.toMatchObject({
      reason: "HTTP 502",
    });
  });

  it("runs a rate-limited call again, and fails when the limit stays", async () => {
    vi.useFakeTimers();
    const calls = vi.fn();
    vi.stubGlobal("fetch", () => {
      calls();

      return calls.mock.calls.length < 2 ? answer({}, 429) : answer({ result: 1 });
    });
    const retried = rpcCall("http://rpc", "getSlot", [], decodeNumber, { retries: 2 });
    await vi.runAllTimersAsync();
    await expect(retried).resolves.toBe(1);

    vi.stubGlobal("fetch", () => answer({}, 429));
    const limited = rpcCall("http://rpc", "getSlot", [], decodeNumber, { retries: 1 });
    const failed = expect(limited).rejects.toBeInstanceOf(RpcError);
    await vi.runAllTimersAsync();
    await failed;
    vi.useRealTimers();
  });
});

describe("sendTransaction", () => {
  it("sends the wire in base64 and returns the signature", async () => {
    const fetched = vi.fn(() => answer({ result: "signature" }));
    vi.stubGlobal("fetch", fetched);

    await expect(sendTransaction("http://rpc", Uint8Array.from([1, 2, 3]))).resolves.toBe(
      "signature"
    );
    const [, init] = fetched.mock.calls[0] as unknown as [string, { body: string }];
    expect(JSON.parse(init.body).params[0]).toBe("AQID");
  });
});

describe("confirmation", () => {
  const polling = { attempts: 3, pollMs: 0 };
  const status = (value: unknown) => answer({ result: { value: [value] } });

  it("ends when the cluster confirms", async () => {
    vi.stubGlobal("fetch", () => status({ err: null, confirmationStatus: "finalized" }));

    await expect(confirmation("http://rpc", "sig", polling)).resolves.toEqual({
      kind: "confirmed",
    });
  });

  it("reports the error of a transaction that landed with one", async () => {
    vi.stubGlobal("fetch", () => status({ err: { InstructionError: [0, "Custom"] } }));

    await expect(confirmation("http://rpc", "sig", polling)).resolves.toMatchObject({
      kind: "failed",
    });
  });

  it("times out when the signature stays unknown", async () => {
    vi.stubGlobal("fetch", () => status(null));

    await expect(confirmation("http://rpc", "sig", polling)).resolves.toEqual({ kind: "timeout" });
  });
});
