import { describe, expect, it } from "vitest";
import type { PreparedText, SignedText } from "@/bunker";
import {
  type BunkerCall,
  nextBunkerAction,
  preparedOf,
  signedOf,
  spendsFrom,
  withOwnerPays,
} from "@/bunker-run";
import type { Outcome } from "@/run";

const failure: Outcome<never> = {
  ok: false,
  ms: 1,
  error: { status: 400, code: "refused", message: "no", logs: [] },
};
const prepared: PreparedText = {
  prepared: {
    display: "",
    guarantees: [],
    keptOutputs: [],
    chained: [],
    measuredMints: [],
    alsoRuns: [],
    heldBack: [],
    implementations: [],
    builders: [],
    preview: "preview",
    text: "text",
    message: "message",
    scheme: "ed25519",
    signer: "owner",
    wallet: "wallet",
    systemWallet: "system",
  },
  reviewed: {
    text: "text",
    display: "",
    guarantees: [],
    systemWallet: "system",
    feePayer: "owner",
    commitment: "commitment",
    serviceChosen: { issuedAt: 0, expiresAt: 1, relayLamports: null },
    guardSteps: [],
  },
  setup: [],
};
const signed: SignedText = { signature: "sig", envelope: null, messageBytes: "bytes" };

const prepare: BunkerCall = {
  kind: "prepare",
  plan: {},
  outcome: { ok: true, ms: 1, value: prepared },
};
const sign: BunkerCall = { kind: "sign", outcome: { ok: true, ms: 1, value: signed } };
const send: BunkerCall = { kind: "send", outcome: { ok: true, ms: 1, value: { signature: "tx" } } };

describe("Bunker run", () => {
  it("runs prepare, sign and send in order, then stops", () => {
    expect(nextBunkerAction([])).toBe("prepare");
    expect(nextBunkerAction([prepare])).toBe("sign");
    expect(nextBunkerAction([prepare, sign])).toBe("send");
    expect(nextBunkerAction([prepare, sign, send])).toBeNull();
  });

  it("stops after a call that failed", () => {
    expect(nextBunkerAction([{ kind: "prepare", plan: {}, outcome: failure }])).toBeNull();
    expect(nextBunkerAction([prepare, { kind: "sign", outcome: failure }])).toBeNull();
  });

  it("reads the prepared and the signed text of the run", () => {
    expect(preparedOf([prepare, sign])).toBe(prepared);
    expect(signedOf([prepare, sign])).toBe(signed);
    expect(signedOf([prepare])).toBeNull();
  });

  it("detects a request that names the system wallet", () => {
    expect(spendsFrom({ intents: [{ inputs: { from: "system" } }] }, "system")).toBe(true);
    expect(spendsFrom({ intents: [{ inputs: { from: "alice" } }] }, "system")).toBe(false);
  });

  it("makes the owner the fee payer", () => {
    expect(withOwnerPays({ payers: { fee: "alice" }, intents: [] }, "owner")).toEqual({
      payers: { fee: "owner" },
      intents: [],
    });
  });
});
