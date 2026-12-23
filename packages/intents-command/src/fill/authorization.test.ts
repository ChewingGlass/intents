import { beforeEach, describe, expect, it } from "vitest";

import type { CommandContext } from "#/context";
import { parse } from "#/parse";
import { IMPLEMENTATION_DOCUMENTS, testContext } from "#/test/definitions";
import { resetService, testCommandService } from "#/test/service";
import { BOB, SOL, VAULT, VECTOR_ACCOUNT, VOTE } from "#/test/wallet";
import { wordsOf } from "#/words";
import { prepare } from "./prepare";
import type { CommandService } from "./service";

function command(text: string, context: CommandContext, service = testCommandService) {
  return prepare(parse(wordsOf(text), context), context, service, VAULT);
}

const STORING_BUILDERS = new Set([
  "chewing.glass/squads.v4.propose",
  "chewing.glass/squads.v4.addToBatch",
]);

beforeEach(() =>
  resetService(
    IMPLEMENTATION_DOCUMENTS.flatMap((document) => {
      if (
        document.implements.startsWith("chewing.glass/token.transfer@") &&
        document.id !== "chewing.glass/system.token.transfer"
      )
        return [];

      if (STORING_BUILDERS.has(document.id)) return [{ ...document, applies: [] }];

      return [document];
    })
  )
);

// biome-ignore lint/security/noSecrets: a public devnet address.
const DEV_USDC_POOL = "3KBZiL2g8C7tiJ32hTv5v3KM7aK9htpqTw4cTXz1HvPt";

describe("commands that enter the signing request", () => {
  it("uses a canonical key before an alias that has the same spelling", async () => {
    const context = testContext({ book: [{ name: BOB, address: VOTE, kind: "person" }] });
    const parsed = await command(`send 1 sol to ${BOB}`, context);

    expect(parsed).toMatchObject({ kind: "ready", prepared: { intent: { inputs: { to: BOB } } } });
  });

  it("closes the Vector account, not its vault, and never from a proposal", async () => {
    const close = `close vector account and send its lamports to ${BOB}`;

    expect(await command(close, testContext())).toMatchObject({
      kind: "ready",
      prepared: { intent: { inputs: { vector: VECTOR_ACCOUNT, receiver: BOB } } },
    });
    expect(await command(`propose transaction ${close}`, teamContext())).toMatchObject({
      kind: "problem",
      key: "transaction/vector",
    });
  });

  it("rejects aliases that name different recipients after case folding", async () => {
    const context = testContext({
      book: [
        { name: "Bob", address: BOB, kind: "person" },
        { name: "bob", address: VOTE, kind: "person" },
      ],
    });
    const parsed = await command("send 1 sol to bob", context);

    expect(parsed).toMatchObject({ kind: "problem", key: "to" });
  });

  it("requires a user-stated swap minimum and retains that exact value", async () => {
    const context = testContext();
    const text = "swap 0.001 sol for devusdc pool orca sol/devusdc";
    const service: CommandService = {
      ...testCommandService,
      matches: async (...args) =>
        (await testCommandService.matches(...args)).map((candidate) => ({
          ...candidate,
          inputs: { minOut: "1" },
        })),
      read: () => {
        throw new Error("The write must not obtain a quote");
      },
    };

    await expect(command(text, context, service)).resolves.toMatchObject({
      kind: "problem",
      key: "minOut",
    });
    await expect(command(`${text} min out 0.5`, context, service)).resolves.toMatchObject({
      kind: "ready",
      prepared: {
        intent: {
          interface: "chewing.glass/token.swap@2.2.0",
          inputs: { minOut: { decimal: "0.5" }, pool: DEV_USDC_POOL },
        },
      },
    });
  });

  it("uses the original nested amount and the mint's decimals", async () => {
    const context = teamContext();
    const service = proposalService(async () => "0");

    await expect(
      command("propose transaction send 1.5 sol to bob", context, service)
    ).resolves.toMatchObject({
      kind: "ready",
      prepared: { intent: { inputs: { transaction: { inputs: { amount: "1500000000" } } } } },
    });
  });

  it("keeps the inputs of the implementation in a nested intent", async () => {
    const service = proposalService(async () => "0");

    await expect(
      command(
        "propose transaction swap 1 sol for devusdc min out 0.5 pool orca sol/devusdc",
        teamContext(),
        service
      )
    ).resolves.toMatchObject({
      kind: "ready",
      prepared: { intent: { inputs: { transaction: { inputs: { pool: DEV_USDC_POOL } } } } },
    });
  });
});

describe("the rent cap of a proposal", () => {
  const proposed = (text: string, rent: string) =>
    command(
      text,
      teamContext(),
      proposalService(async () => rent)
    ).then((preparation) =>
      preparation.kind === "ready" ? preparation.prepared.intent.inputs.rentCap : preparation
    );

  it("states the rent that the service measures for the vault", async () => {
    await expect(proposed("propose transaction send 1 sol to bob", "844600")).resolves.toBe(
      "844600"
    );
  });

  it("states none when the transaction spends no rent", async () => {
    await expect(proposed("propose transaction send 1 sol to bob", "0")).resolves.toBeNull();
  });

  it("states the rent of a transaction that joins a batch", async () => {
    await expect(proposed("add batch 3 send 1 sol to bob", "2039280")).resolves.toBe("2039280");
  });

  it("keeps the rent cap that the command states", async () => {
    await expect(
      proposed("propose transaction rent cap 5000 send 1 sol to bob", "844600")
    ).resolves.toBe("5000");
  });
});

function teamContext(): CommandContext {
  return testContext(
    {
      multisigs: [
        {
          name: "team",
          address: VOTE,
          vault: VAULT,
          threshold: 1,
          proposals: [],
          holdings: [{ ...SOL, amount: 2, units: "2000000000" }],
        },
      ],
    },
    { kind: "multisig", name: "team" }
  );
}

/// Applies every implementation, answers the next transaction index, and measures `rent`.
function proposalService(rent: CommandService["proposalRent"]): CommandService {
  return {
    ...testCommandService,
    matches: async (...args) =>
      (await testCommandService.matches(...args)).map((candidate) => ({
        ...candidate,
        inputs: { amount: "1" },
      })),
    read: async (body) => ({
      interface: body.interface,
      implementation: body.implementation ?? "",
      recipe: "read",
      outputs: { transactionIndex: "42", nextNumber: "1" },
      rawOutputs: "",
      message: "",
      display: "",
    }),
    proposalRent: rent,
  };
}
