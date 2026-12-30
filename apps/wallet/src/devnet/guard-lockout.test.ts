import { SCOPE_GUARD_PROGRAM } from "@intents/client/vector-create-review";
import type { IntentRequest } from "@intents/command/fill/prepare";
import { describe, expect, it } from "vitest";

import { MIN_OWN_SOL_CAP_LAMPORTS, type OwnGuardState, ownGuardProblem } from "./guard-lockout";

const SOL = "11111111111111111111111111111111";
const intent = (name: string, inputs: Record<string, unknown>) =>
  ({ interface: `solana.org/${name}@^1`, inputs }) as unknown as IntentRequest;

const empty: OwnGuardState = {
  scope: "Own",
  vault: "Vault",
  config: "Config",
  stored: null,
  counterExists: false,
};
const ready: OwnGuardState = {
  ...empty,
  stored: { caps: [], unlisted: "refuse", timingCount: 0, timings: [] },
  counterExists: true,
};
const addGuard = intent("scope.addGuard", {
  scope: "Own",
  program: SCOPE_GUARD_PROGRAM,
  config: "Config",
});
const limit = (amount: bigint, mint = SOL) =>
  intent("guard.limitOutflow", { scope: "Own", mint, amount: String(amount) });
const register = intent("guard.register", { scope: "Own", wallet: "Vault" });

describe("a guard on the bunker's own scope", () => {
  it("is added once the config and the vault's counter exist", () => {
    expect(ownGuardProblem([addGuard], ready)).toBeNull();
    expect(
      ownGuardProblem([limit(MIN_OWN_SOL_CAP_LAMPORTS), register, addGuard], empty)
    ).toBeNull();
  });

  it("is added by a cap of the vault alone, which creates the config and the counter", () => {
    const cap = intent("guard.limitOutflow", {
      scope: "Own",
      authority: "Vault",
      wallet: "Vault",
      mint: SOL,
      amount: String(MIN_OWN_SOL_CAP_LAMPORTS),
    });

    expect(ownGuardProblem([cap], empty)).toBeNull();
    expect(ownGuardProblem([cap, addGuard], empty)).toBeNull();
  });

  it("is refused without a config or a counter", () => {
    expect(ownGuardProblem([addGuard], empty)).toContain("Set a limit first");
    const othersCap = intent("guard.limitOutflow", {
      scope: "Own",
      authority: "Vault",
      wallet: "Other",
      mint: SOL,
      amount: String(MIN_OWN_SOL_CAP_LAMPORTS),
    });
    expect(ownGuardProblem([othersCap], empty)).toContain("counter of another wallet");
    expect(ownGuardProblem([othersCap, register], empty)).toBeNull();
  });

  it("is refused for another program or another config", () => {
    const other = intent("scope.addGuard", {
      scope: "Own",
      program: SCOPE_GUARD_PROGRAM,
      config: "X",
    });

    expect(ownGuardProblem([other], ready)).toContain("only the scope guard");
  });

  it("reads a SOL cap that the command bar states as a decimal amount", () => {
    const decimal = (amount: string) =>
      intent("guard.limitOutflow", { scope: "Own", mint: SOL, amount: { decimal: amount } });

    expect(ownGuardProblem([decimal("0.5")], ready)).toBeNull();
    expect(ownGuardProblem([decimal("0.001")], ready)).toContain("0.01 SOL");
    expect(
      ownGuardProblem(
        [intent("guard.limitOutflow", { scope: "Own", mint: SOL, amount: {} })],
        ready
      )
    ).toContain("0.01 SOL");
  });

  it("keeps a SOL cap that pays the relay fees", () => {
    expect(ownGuardProblem([limit(MIN_OWN_SOL_CAP_LAMPORTS - 1n)], ready)).toContain("0.01 SOL");
    expect(ownGuardProblem([limit(1n, "Token")], ready)).toBeNull();

    const removeSol = intent("guard.removeOutflowLimit", { scope: "Own", mint: SOL });
    expect(ownGuardProblem([removeSol], ready)).toContain("0.01 SOL");
  });

  it("refuses a delay on a schedule, and any timing on the removal of the guard", () => {
    const timing = (action: string, delaySeconds: string, cooldownSeconds = "0") =>
      intent("guard.delayAction", { scope: "Own", action, delaySeconds, cooldownSeconds });

    expect(ownGuardProblem([timing("scope.removeGuard", "60")], ready)).toContain("Do not delay");
    expect(ownGuardProblem([timing("scope.removeGuard", "0", "60")], ready)).toContain("cool down");
    expect(ownGuardProblem([timing("guard.schedule", "60")], ready)).toContain("Do not delay");
    expect(ownGuardProblem([timing("guard.schedule", "0", "60")], ready)).toBeNull();
    expect(ownGuardProblem([timing("token.transfer", "60")], ready)).toBeNull();
  });
});
