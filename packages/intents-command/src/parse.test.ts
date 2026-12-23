import { describe, expect, it } from "vitest";

import { choicesFor, resolvedValue } from "#/choices";
import type { Scope } from "#/context";
import type { Multisig } from "#/model/wallet";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { definition, OFFERED, testContext } from "#/test/definitions";
import { BOB, SOL, VAULT, VOTE } from "#/test/wallet";
import { wordsOf } from "#/words";

const read = (text: string, scope: Scope = { kind: "wallet" }, multisigs: Multisig[] = []) =>
  parse(wordsOf(text), testContext({ multisigs }, scope));

const TEAM: Multisig = {
  name: "team",
  // biome-ignore lint/security/noSecrets: a public devnet address.
  address: "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU",
  vault: BOB,
  threshold: 2,
  holdings: [{ ...SOL, amount: 2, units: "2000000000" }],
  proposals: [{ index: "3", description: "token transfer", approvals: [] }],
};

describe("parse", () => {
  describe("a verb that two organizations publish", () => {
    const transfer = definition("chewing.glass/token.transfer");
    const theirs = { ...transfer, id: "team.test/token.transfer" };
    const contextOf = (chosen: string[]) => {
      const definitions = new Map([...OFFERED.definitions, [theirs.id, theirs]]);
      const offered = { ...OFFERED, definitions, chosen };
      return testContext({}, { kind: "wallet" }, new Map(), [], offered);
    };
    const action = (text: string, chosen: string[]) =>
      parse(wordsOf(text), contextOf(chosen)).action?.id;

    it("reads as the higher-ranked organization's action when both fill it", () => {
      expect(action("send 1 sol to bob", ["chewing.glass", "team.test"])).toBe(transfer.id);
      expect(action("send 1 sol to bob", ["team.test", "chewing.glass"])).toBe(theirs.id);
    });

    it("reads as the organization that leads the command", () => {
      const qualified = parse(
        wordsOf("team.test send 1 sol to bob"),
        contextOf(["chewing.glass", "team.test"])
      );
      expect(qualified.action?.id).toBe(theirs.id);
      expect(qualified.values).toMatchObject({ amount: "1", to: "bob" });
    });
  });

  it("takes a unit word after an amount whose interface names its mint", () => {
    const liquid = definition("chewing.glass/stake.liquid");
    const named = {
      ...liquid,
      inputs: liquid.inputs.map((input) =>
        input.name === "amount" ? { ...input, display: { amount: { mint: SOL.mint } } } : input
      ),
    };
    const offered = {
      ...OFFERED,
      definitions: new Map([...OFFERED.definitions, [named.id, named]]),
    };
    const context = testContext({}, { kind: "wallet" }, new Map(), [], offered);
    const read = (text: string) => parse(wordsOf(text), context);

    expect(read("liquid stake 0.01 sol in jito").values).toMatchObject({
      amount: "0.01",
      pool: "Jito",
    });
    expect(checked(read("liquid stake 0.01 sol in jito"), context).problems).toEqual({});
    expect(checked(read("liquid stake 0.01 usdc in jito"), context).problems).toEqual({
      amount: "the amount is in SOL, not usdc",
    });
    expect(checked(read("liquid stake 2 in jito"), context).problems).toEqual({
      amount: "more than the 1.5 SOL held",
    });
  });

  it("takes a filler's synonym, as in swap 1 sol to usdc", () => {
    expect(read("swap 1 sol to usdc").values).toMatchObject({ sell: "SOL", buy: "USDC" });
    expect(read("deposit 1 sol in kamino lend sol").values.vault).toBe("Kamino Lend SOL");
  });

  it("keeps a filler that the display writes over a synonym of another filler", () => {
    const moved = {
      ...definition("chewing.glass/token.transfer"),
      id: "chewing.glass/token.move",
      display: "Move {inputs.amount} for {inputs.mint} to {inputs.to}",
    };
    const offered = {
      ...OFFERED,
      definitions: new Map([...OFFERED.definitions, [moved.id, moved]]),
    };
    const context = testContext({}, { kind: "wallet" }, new Map(), [], offered);
    const parsed = parse(wordsOf(`move 1 to ${BOB}`), context);

    expect(parsed.action?.id).toBe(moved.id);
    expect(parsed.values).toMatchObject({ amount: "1", to: BOB });
    expect(parsed.values.mint ?? "").toBe("");
  });

  it("reads a shared verb as the action whose words fill the most slots", () => {
    expect(read(`label ${BOB} as bob`).action?.id).toBe("chewing.glass/labels.add");
    const registry = read(`label ${BOB} as bob of kinds wallet in list assets of chewing.glass`);
    expect(registry.action?.id).toBe("chewing.glass/registry.addLabels");
    expect(registry.values.organization).toBe("chewing.glass");
  });

  it("keeps a mint that the vault does not hold in its own slot", () => {
    const solOnly = testContext({ holdings: [{ ...SOL, amount: 2, units: "2000000000" }] });
    const parsed = parse(wordsOf("swap 1 usdc for sol"), solOnly);

    expect(parsed.values).toMatchObject({ sell: "usdc", buy: "SOL" });
    expect(checked(parsed, solOnly).problems).toMatchObject({ sell: "you hold no usdc" });
  });

  it("reads an implementation that via names before the template", () => {
    const parsed = read("deposit via kamino-lend 1 sol into");
    expect(parsed.values["@via"]).toBe("kamino-lend");
    expect(parsed.values.amount).toBe("1");
  });

  it("reads a send into its inputs", () => {
    const parsed = read("send 5 usdc to bob");
    expect(parsed.action?.id).toBe("chewing.glass/token.transfer");
    expect(parsed.values).toEqual({ amount: "5", mint: "USDC", to: "bob" });
    expect(parsed.roles.map((role) => role.kind)).toEqual(["verb", "slot", "slot", "word", "slot"]);
  });

  it("reads a value that a trailing comma ends", () => {
    expect(read("send 5 usdc, to bob,").values).toEqual({ amount: "5", mint: "USDC", to: "bob" });
  });

  it("reads the words after commas as the values of a list slot", () => {
    const members = { members: `bob,${VOTE}`, threshold: "1" };
    expect(read(`create multisig of bob, ${VOTE} needing 1`).values).toEqual(members);
    expect(read(`create multisig of bob,${VOTE} needing 1`).values).toEqual(members);
    expect(read(`create multisig of bob, ${VOTE}, needing 1`).values).toEqual(members);
    expect(read(`label bob, ${VOTE} as friend, "my validator"`).values).toEqual({
      addresses: `bob,${VOTE}`,
      labels: "friend,my validator",
      kinds: "wallet,wallet",
    });
  });

  it("reads a label with a hyphen as a later value of a list, before or without the threshold", () => {
    const book = [{ name: "solflare-main", address: VOTE, kind: "wallet" }];
    const listed = (text: string) => parse(wordsOf(text), testContext({ book })).values;
    const members = { members: `${BOB},solflare-main` };
    expect(listed(`create multisig of ${BOB}, solflare-main`)).toEqual(members);
    expect(listed(`create multisig of ${BOB}, solflare-main,`)).toEqual(members);
    expect(listed(`create multisig of ${BOB}, solflare-main needing 1`)).toEqual({
      ...members,
      threshold: "1",
    });
    expect(listed(`create multisig of ${BOB},solflare-main, needing 1`)).toEqual({
      ...members,
      threshold: "1",
    });
  });

  it("reads the vault by the label that the owner's book gives it", () => {
    const book = [
      { name: "my vault", address: VAULT, kind: "wallet" },
      { name: "bob", address: BOB, kind: "person" },
    ];
    const context = testContext({ book });
    const parsed = parse(wordsOf("create multisig of my vault, bob needing 1"), context);
    expect(parsed.values).toEqual({ members: "my vault,bob", threshold: "1" });
    expect(checked(parsed, context)).toEqual({ problems: {}, missing: [] });

    const members = parsed.action?.phrase.steps.find((step) => step.kind === "slot");
    if (members?.kind !== "slot" || parsed.action === null) throw new Error("no members slot");
    const slot = { context, action: parsed.action, values: parsed.values, acting: parsed.acting };
    expect(resolvedValue(choicesFor(members, slot), "my vault")).toBe(VAULT);
  });

  it("reads no word as the vault when the owner's book does not label it", () => {
    for (const typed of ["me", "vault", "self"]) {
      expect(read(`send 1 sol to ${typed}`).values.to).toBe(typed);
    }
  });

  it("reads a comma around a slot that takes one value as a separator", () => {
    expect(read("send 5, usdc, to bob").values).toEqual({ amount: "5", mint: "USDC", to: "bob" });
    expect(read("create multisig of bob needing 1, approvals").values).toEqual({
      members: "bob",
      threshold: "1",
    });
  });

  it("keeps a comma between digits in its number", () => {
    expect(read("send 1,000 usdc to bob").values).toEqual({
      amount: "1,000",
      mint: "USDC",
      to: "bob",
    });
  });

  it("takes the longest verb, so send all is not send", () => {
    expect(read("send all usdc to bob").action?.id).toBe("chewing.glass/token.transferAll");
  });

  it("names a step that a word matches exactly, past a skipped filler word", () => {
    expect(read(`stake 1 ${VOTE}`).values).toEqual({ amount: "1", validator: VOTE });
    expect(read("send 5 usdc to to bob").values.to).toBe("bob");
  });

  it("reads an option by the words of its name, and none as no value", () => {
    expect(read("send 1 sol to bob memo hello").values).toMatchObject({ memo: "hello" });
    expect(
      read(
        "create token Glass GLS with metadata https://a.b/t.json and issue 5 freeze authority none"
      ).values
    ).toMatchObject({
      freezeAuthority: "",
      supply: "5",
    });
    expect(read("swap 1 sol for devusdc pool orca sol/devusdc min out 0.5").values).toMatchObject({
      pool: "Orca SOL/devUSDC",
      minOut: "0.5",
    });
  });

  it("reads every word of a text that ends the command, up to an option", () => {
    const memo = (text: string) => read(text).values.memo;
    const roles = (text: string) => read(text).roles.map((role) => role.kind);

    expect(memo("send 1 sol to bob memo hello there")).toBe("hello there");
    expect(roles("send 1 sol to bob memo hello there")).not.toContain("extra");
    expect(memo("send 1 sol to bob memo rent for may, june")).toBe("rent for may, june");
    expect(memo('send 1 sol to bob memo "hello there"')).toBe("hello there");
    expect(read("send 1 sol to bob memo hello there via x").values).toMatchObject({
      memo: "hello there",
      "@via": "x",
    });
  });

  it("reads one word of a text before the template ends, or one quoted word", () => {
    expect(read('send memo "hi there" 1 sol to bob').values).toMatchObject({
      memo: "hi there",
      amount: "1",
      to: "bob",
    });
    expect(read("send memo hi 1 sol to bob").values).toMatchObject({ memo: "hi", amount: "1" });
  });

  it("reads an option by every word of its camelCase name, so min a is not min", () => {
    // biome-ignore lint/security/noSecrets: a public devnet address.
    const position = "G7atc7TrEqZ68zH9nka8WWmr3A8rVt6oXNYH86W42N7r";
    const reduce = read(`reduce liquidity of ${position} by 10000 bps min a 0.001 min b 0.02`);

    expect(reduce.values).toMatchObject({ minA: "0.001", minB: "0.02" });
  });

  it("reads the unit that the display writes after a whole number", () => {
    // biome-ignore lint/security/noSecrets: a public devnet address.
    const position = "G7atc7TrEqZ68zH9nka8WWmr3A8rVt6oXNYH86W42N7r";
    const unitOf = (text: string) => read(text).roles.at(-1);

    expect(unitOf(`reduce liquidity of ${position} by 5000 bps`)).toEqual({
      kind: "unit",
      key: "shareBps",
      word: "bps",
    });
    expect(unitOf(`set loosening delay of scope ${position} to 1 hour`)?.kind).toBe("unit");
    expect(unitOf(`reduce liquidity of ${position} by 5000 sol`)?.kind).toBe("extra");
  });

  it("reads via as the implementation", () => {
    expect(read("deposit 1 sol into kamino via kamino-lend-sol").values).toMatchObject({
      "@via": "kamino-lend-sol",
    });
  });

  it("reads the rest of a proposal as a nested command that the multisig's vault signs", () => {
    const parsed = read(
      "propose transaction send 1 sol to bob",
      { kind: "multisig", name: "team" },
      [TEAM]
    );
    expect(parsed.action?.id).toBe("chewing.glass/multisig.propose");
    expect(parsed.nested?.parsed.action?.id).toBe("chewing.glass/token.transfer");
    expect(parsed.nested?.parsed.values).toEqual({ amount: "1", mint: "SOL", to: "bob" });
    expect(parsed.nested?.parsed.acting.address).toBe(TEAM.vault);
    expect(parsed.roles.at(-1)).toEqual({ kind: "slot", key: "transaction/to" });
  });

  it("leaves a multisig's label out of a recipient slot and keeps the label of its vault", () => {
    const book = [
      { name: "team", address: TEAM.address, kind: "multisig" },
      { name: "team vault", address: TEAM.vault, kind: "vault" },
    ];
    const context = testContext({ book, multisigs: [TEAM] });
    const parsed = parse(wordsOf("send 1 sol to team"), context);
    const to = parsed.action?.phrase.steps.find(
      (step) => step.kind === "slot" && step.key === "to"
    );
    if (to?.kind !== "slot" || parsed.action === null) throw new Error("no recipient slot");
    const slot = { context, action: parsed.action, values: parsed.values, acting: parsed.acting };
    const choices = choicesFor(to, slot);
    expect(choices.filter((choice) => choice.value === TEAM.vault).map((c) => c.label)).toEqual([
      "team vault",
    ]);
    expect(choices.some((choice) => choice.label === "team")).toBe(false);
    expect(choices.some((choice) => choice.value === TEAM.address)).toBe(false);
    expect(resolvedValue(choices, "team")).toBe(TEAM.vault);
  });

  it("reads a proposal by its number", () => {
    const parsed = read("approve transaction #3", { kind: "multisig", name: "team" }, [TEAM]);
    expect(parsed.values).toEqual({ transactionIndex: "#3" });
  });
});
