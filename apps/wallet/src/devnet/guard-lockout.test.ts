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
  stored: { caps: [], unlisted: "refuse", timingCount: 0 },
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
      authority: "Other",
      mint: SOL,
      amount: String(MIN_OWN_SOL_CAP_LAMPORTS),
    });
    expect(ownGuardProblem([othersCap, addGuard], empty)).toContain("guard counter");
  });

  it("is refused for another program or another config", () => {
    const other = intent("scope.addGuard", {
      scope: "Own",
      program: SCOPE_GUARD_PROGRAM,
      config: "X",
    });

    expect(ownGuardProblem([other], ready)).toContain("only the scope guard");
  });

  it("keeps a SOL cap that pays the relay fees", () => {
    expect(ownGuardProblem([limit(MIN_OWN_SOL_CAP_LAMPORTS - 1n)], ready)).toContain("0.01 SOL");
    expect(ownGuardProblem([limit(1n, "Token")], ready)).toBeNull();

    const removeSol = intent("guard.removeOutflowLimit", { scope: "Own", mint: SOL });
    expect(ownGuardProblem([removeSol], ready)).toContain("0.01 SOL");
  });

  it("refuses a delay on the removal of the guard and on a schedule", () => {
    const delay = (action: string) => intent("guard.delayAction", { scope: "Own", action });

    expect(ownGuardProblem([delay("scope.removeGuard")], ready)).toContain("Do not delay");
    expect(ownGuardProblem([delay("guard.schedule")], ready)).toContain("Do not delay");
    expect(ownGuardProblem([delay("token.transfer")], ready)).toBeNull();
  });
});
