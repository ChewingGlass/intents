import type { BatchedRead } from "@intents/client/service";
import { describe, expect, it } from "vitest";

import { parse } from "#/parse";
import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { testCommandService } from "#/test/service";
import { USDC_MINT, VAULT } from "#/test/wallet";
import { wordsOf } from "#/words";
import { probesOf } from "./probe-reads";
import type { CommandService } from "./service";

// biome-ignore lint/security/noSecrets: a public devnet address.
const KAMINO_USDC = "HRwMj8uuoGVWCanKzKvpTWN5ZvXjtjKGxcFbn2qTPKMW";
const SOL = "11111111111111111111111111111111";

/// The position read reports USDC for Kamino Lend USDC and SOL for every other vault.
const positions: CommandService = {
  ...testCommandService,
  matches: async () => [],
  read: async (read: BatchedRead) => ({
    interface: read.interface,
    implementation: read.implementation ?? "",
    recipe: "read",
    outputs: { asset: read.inputs.vault === KAMINO_USDC ? USDC_MINT : SOL },
    rawOutputs: "",
    message: "",
    display: "",
  }),
};

describe("row reads", () => {
  it("ranks the vaults of the typed asset first, and says what the others take", async () => {
    const text = "deposit 1 sol into ";
    const base = testContext();
    const probes = await probesOf(parse(wordsOf(text), base), base, positions, VAULT);
    const context = { ...base, probes };
    const rows = hintAt(text, text.length, context).items.map((item) => [item.label, item.detail]);

    expect(rows.at(-1)).toEqual(["Kamino Lend USDC", "takes USDC, not SOL"]);
    expect(rows[0]?.[1]).not.toContain("takes");
  });
});

/// Every implementation is approved and refuses with its `failed` input, and no read refuses a row.
function refusing(failed: { input: string; message: string }[]): CommandService {
  return {
    ...positions,
    matches: async () =>
      failed.map((one, index) => ({
        id: `chewing.glass/route${index}`,
        version: "1.0.0",
        recipe: "static",
        approved: true,
        deprecation: null,
        restrictions: "notStated",
        newestRestrictions: null,
        status: "doesNotApply",
        reason: one.message,
        failed: one,
        inputs: null,
      })),
    read: async (read: BatchedRead) => ({
      ...(await positions.read(read)),
      outputs: { asset: SOL },
    }),
  };
}

async function vaultDetails(service: CommandService): Promise<string[]> {
  const text = "deposit 1 sol into ";
  const base = testContext();
  const probes = await probesOf(parse(wordsOf(text), base), base, service, VAULT);
  return hintAt(text, text.length, { ...base, probes }).items.map((item) => item.detail);
}

describe("probe refusals", () => {
  it("say why a row cannot work when every route refuses a given value", async () => {
    const details = await vaultDetails(
      refusing([
        { input: "vault", message: "the vault is closed" },
        { input: "amount", message: "the amount is too small" },
      ])
    );

    expect(details).toContain("the vault is closed");
  });

  it("say nothing when a route refuses an input that the person did not give", async () => {
    const details = await vaultDetails(
      refusing([
        { input: "vault", message: "the vault is closed" },
        { input: "pool", message: "no pool" },
      ])
    );

    expect(details).not.toContain("the vault is closed");
  });
});
