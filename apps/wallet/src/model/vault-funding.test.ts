import { describe, expect, it } from "vitest";

import type { Vote } from "@/model/votes";
import { SOL } from "@/tokens";
import {
  executeRefusal,
  fundedVotes,
  proposeWarning,
  solUnits,
  vaultShortfall,
} from "./vault-funding";

/// The rent of the 338-byte guard account of a devnet Token-2022 send.
const GUARD_RENT = 1_199_950n;
const buttons = (votes: Vote[]) => votes.map((vote) => ({ vote, label: vote }));

describe("vaultShortfall", () => {
  it("finds a vault with no SOL short of the guard account's rent for a token send", () => {
    expect(vaultShortfall(0n, GUARD_RENT, 0n)).toEqual({ held: 0n, needed: GUARD_RENT });
  });

  it("adds the SOL that the proposal sends to the rent", () => {
    const sent = 1_000_000_000n;

    expect(vaultShortfall(sent, GUARD_RENT, sent)).toEqual({
      held: sent,
      needed: sent + GUARD_RENT,
    });
    expect(vaultShortfall(sent + GUARD_RENT, GUARD_RENT, sent)).toBeNull();
  });
});

describe("the messages", () => {
  it("name the vault's SOL and what the execution needs", () => {
    const shortfall = { held: 0n, needed: GUARD_RENT };

    expect(executeRefusal(shortfall)).toContain("holds 0 SOL");
    expect(executeRefusal(shortfall)).toContain("at least 0.00119995 SOL");
    expect(proposeWarning(shortfall)).toContain("at least 0.00119995 SOL");
  });
});

describe("fundedVotes", () => {
  it("withholds execute and says why while the vault is short", () => {
    const shortfall = { held: 0n, needed: GUARD_RENT };
    const funded = fundedVotes(buttons(["execute", "cancel"]), ["execute", "cancel"], shortfall);

    expect(funded.buttons.map((button) => button.vote)).toEqual(["cancel"]);
    expect(funded.refusal).toBe(executeRefusal(shortfall));
  });

  it("refuses an execution that the state allows before the service answers", () => {
    const shortfall = { held: 0n, needed: GUARD_RENT };

    expect(fundedVotes([], ["execute"], shortfall).refusal).toBe(executeRefusal(shortfall));
  });

  it("keeps every button of a funded vault, and of a row with no execute", () => {
    const shortfall = { held: 0n, needed: GUARD_RENT };

    const kept = (votes: Vote[]) => ({ buttons: buttons(votes), refusal: null });

    expect(fundedVotes(buttons(["execute"]), ["execute"], null)).toEqual(kept(["execute"]));
    expect(fundedVotes(buttons(["approve"]), ["approve"], shortfall)).toEqual(kept(["approve"]));
  });
});

describe("solUnits", () => {
  it("reads the vault's SOL, and none when the holdings list no SOL", () => {
    expect(solUnits([{ ...SOL, amount: 0.5, units: "500000000" }])).toBe(500_000_000n);
    expect(solUnits([])).toBe(0n);
  });
});
