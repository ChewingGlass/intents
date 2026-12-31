import { describe, expect, it } from "vitest";

import { short } from "#/model/addresses";
import { parse } from "#/parse";
import { checked } from "#/problems";
import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { BOB, VAULT, VOTE } from "#/test/wallet";
import { wordsOf } from "#/words";

const check = (text: string) => {
  const context = testContext();
  return checked(parse(wordsOf(text), context), context);
};

describe("problems", () => {
  it("finds an amount above the balance of a mint that the action sends", () => {
    expect(check("send 30 usdc to bob").problems).toEqual({ amount: "more than the 20 USDC held" });
    expect(check("send 20 usdc to bob").problems).toEqual({});
    expect(check("send all usdc to bob").problems).toEqual({});
  });

  it("finds a mint that the action sends but the acting address does not hold", () => {
    expect(check("send 1 msol to bob").problems).toEqual({ mint: "you hold no msol" });
    expect(check("send 1 usdc to bob").problems).toEqual({});
  });

  it("says that a send to the vault itself is no send", () => {
    const context = testContext({ book: [{ name: "vault 0", address: VAULT, kind: "wallet" }] });
    const problems = (text: string) => checked(parse(wordsOf(text), context), context).problems;
    expect(problems("exact payment of 1 sol to vault 0")).toEqual({
      to: "vault 0 is the sender",
    });
    expect(problems("issue 1 glas to vault 0")).toEqual({});
  });

  it("leaves a multisig account out of destinations, shows every other label, and refuses the account", () => {
    const account = "Stake11111111111111111111111111111111111111";
    const vault = "Vote111111111111111111111111111111111111111";
    const context = testContext({
      book: [
        { name: "ops", address: account, kind: "multisig" },
        { name: "ops treasury", address: vault, kind: "vault" },
      ],
      multisigs: [
        { name: "ops", address: account, vault, threshold: 1, holdings: [], proposals: [] },
      ],
    });
    const problems = (text: string) => checked(parse(wordsOf(text), context), context).problems;
    const items = (text: string) => hintAt(text, text.length, context).items;

    for (const text of ["send 1 sol to ", "exact payment of 1 sol to "]) {
      expect(items(text).find((item) => item.label === "ops treasury")?.detail).toBe(short(vault));
      expect(
        items(text).filter((item) => item.label === "ops" || item.detail === short(account))
      ).toEqual([]);
      expect(items(text).filter((item) => item.detail === short(vault))).toHaveLength(1);
    }

    expect(problems("send 1 sol to ops treasury")).toEqual({});
    expect(problems(`send 1 sol to ${vault}`)).toEqual({});
    expect(problems(`send 1 sol to ${account}`)).toEqual({
      to: `${account} is a multisig account, which cannot receive funds. Its vault is ${vault}.`,
    });

    expect(items("create multisig of ").find((item) => item.label === "ops")).toBeUndefined();
    expect(items("forget ").find((item) => item.label === "ops")?.detail).toBe(short(account));
    expect(problems(`forget ${account}`)).toEqual({});
  });

  it("leaves the bunker's own scope out of destinations, and offers it where a slot takes a scope", () => {
    const scope = "Stake11111111111111111111111111111111111111";
    const context = testContext({
      book: [{ name: "Bunker 0 scope", address: scope, kind: "scope" }],
      ownScope: scope,
    });
    const items = (text: string) => hintAt(text, text.length, context).items;

    for (const text of ["send 1 sol to ", "exact payment of 1 sol to "]) {
      expect(items(text).filter((item) => item.label === "Bunker 0 scope")).toEqual([]);
    }

    expect(items("forget ").find((item) => item.label === "Bunker 0 scope")?.detail).toBe(
      short(scope)
    );
  });

  it("offers the vault of a followed multisig as a recipient, under the multisig's name", () => {
    const account = "Stake11111111111111111111111111111111111111";
    const vault = "Vote111111111111111111111111111111111111111";
    const context = testContext({
      book: [{ name: "ops", address: account, kind: "multisig" }],
      multisigs: [
        { name: "ops", address: account, vault, threshold: 1, holdings: [], proposals: [] },
      ],
    });
    const text = "send 1 sol to ";
    const row = hintAt(text, text.length, context).items.find((item) => item.label === "ops");

    expect(row?.detail).toBe(`multisig vault · ${short(vault)}`);
    expect(checked(parse(wordsOf("send 1 sol to ops"), context), context).problems).toEqual({});
  });

  it("says how to keep a name of two words whole", () => {
    expect(
      check("create token Glass Coin GLAS https://example.com/t.json 1000").problems
    ).toMatchObject({
      uri: 'a URL, such as https://example.com/token.json. Put a name of several words in quotes, as "Glass Coin"',
    });
    expect(
      check('create token "Glass Coin" GLAS https://example.com/t.json 1000').problems.uri
    ).toBe(undefined);
  });

  it("says that a token is no address", () => {
    expect(check("send 1 sol to usdc").problems).toEqual({
      to: "usdc is a token, and this slot takes a label or an address",
    });
    expect(check("liquid stake 0.01 sol in jito").problems).toEqual({});
  });

  it("names the value of a list that fails its type", () => {
    expect(check("create multisig of bob, carol needing 1").problems).toEqual({
      members: "carol is not a label or an address",
    });
    expect(check(`create multisig of bob, ${VOTE} needing 1`).problems).toEqual({});
  });

  it("finds no problem in a list that ends with a book label that holds a hyphen", () => {
    const context = testContext({
      book: [{ name: "solflare-main", address: VOTE, kind: "wallet" }],
    });
    const parsed = parse(wordsOf(`create multisig of ${BOB}, solflare-main needing 1`), context);
    expect(checked(parsed, context)).toEqual({ problems: {}, missing: [] });
  });

  it("finds a value that fails its type", () => {
    expect(check("send 1 usdc to carol").problems).toEqual({
      to: "carol is not a label or an address",
    });
    expect(check("send x usdc to bob").problems).toEqual({
      amount: "an amount is a number, such as 1.5, or all",
    });
    expect(check("mint collectible Glass with metadata glass.json").problems).toEqual({
      uri: "a URL, such as https://example.com/token.json",
    });
    expect(
      check(`mint collectible Glass with metadata https://a.b/${"x".repeat(200)}`).problems
    ).toEqual({
      uri: "at most 200 characters",
    });
    expect(
      check("create token G G with metadata https://a.b/t.json and issue 5 decimals 300").problems
    ).toEqual({
      decimals: "at most 255",
    });
  });

  it("lists the required slots that hold nothing yet", () => {
    expect(check("send 1 usdc").missing).toEqual(["to"]);
    expect(check("send 1 usdc to bob").missing).toEqual([]);
  });
});
