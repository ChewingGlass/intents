import { describe, expect, it } from "vitest";

import { hintAt } from "#/suggest";
import { testContext } from "#/test/definitions";
import { BOB, VAULT, VOTE } from "#/test/wallet";

const at = (text: string, matches: ReadonlyMap<string, readonly string[]> = new Map()) =>
  hintAt(text, text.length, testContext({}, { kind: "wallet" }, matches));

const labels = (text: string) => at(text).items.map((item) => item.label);

describe("suggest", () => {
  it("offers the verbs that start the typed text, and the template after the first", () => {
    const hint = at("sen");
    expect(hint.items.map((item) => item.word)).toEqual(["send", "send all"]);
    expect(hint.completion).toBe("d");
  });

  it("offers only held tokens for a mint that the action sends", () => {
    expect(labels("send 1 ")).toEqual(["SOL", "USDC", "GLAS"]);
  });

  it("offers the organization's mints too for a mint that the action receives", () => {
    expect(labels("swap 1 sol for ")).toEqual(
      expect.arrayContaining(["SOL", "USDC", "GLAS", "devUSDC", "mSOL", "Kamino USDC shares"])
    );
  });

  it("offers the whole book and the vault for an address with no label kind", () => {
    expect(at("send 1 sol to ").items.map((item) => [item.label, item.detail])).toEqual([
      ["bob", "devn…MMkE"],
      ["6cuX…xSHy", "your vault"],
    ]);
  });

  it("offers the vault for the words that name it, and writes its address", () => {
    for (const typed of ["me", "my", "vault", "self"]) {
      const text = `send 1 sol to ${typed}`;
      expect(at(text).items.map((item) => [item.label, item.insert])).toEqual([
        ["6cuX…xSHy", `${VAULT} `],
      ]);
    }
  });

  it("shows the vault once, by the label that the book gives it", () => {
    const book = [
      { name: "bob", address: BOB, kind: "person" },
      { name: "main", address: VAULT, kind: "wallet" },
    ];
    const offered = (text: string) =>
      hintAt(text, text.length, testContext({ book })).items.map((item) => [
        item.label,
        item.detail,
      ]);
    expect(offered("send 1 sol to ")).toEqual([
      ["bob", "devn…MMkE"],
      ["main", "your vault"],
    ]);
    expect(offered("send 1 sol to me")).toEqual([["main", "your vault"]]);
  });

  it("does not offer the vault where the slot takes one label kind", () => {
    expect(labels("stake 1 with ")).not.toContain("6cuX…xSHy");
    expect(labels("deposit 1 sol into ")).not.toContain("6cuX…xSHy");
    expect(labels("deposit 1 sol into me")).toEqual([]);
  });

  it("offers only the entries of an input's label kind", () => {
    expect(labels("stake 1 with ")).toEqual(["Validator vgcD…nWjG"]);
    expect(labels("deposit 1 sol into ")).toEqual(["Kamino Lend USDC", "Kamino Lend SOL"]);
    expect(labels("liquid stake 1 in ")).toEqual(["Jito", "Marinade"]);
  });

  it("offers a book entry for an input whose label kind it has", () => {
    const book = [
      { name: "bob", address: BOB, kind: "wallet" },
      { name: "my vault", address: VOTE, kind: "vault" },
    ];
    const hint = hintAt("deposit 1 sol into ", 19, testContext({ book }));
    expect(hint.items.map((item) => item.label)).toEqual([
      "Kamino Lend USDC",
      "Kamino Lend SOL",
      "my vault",
    ]);
  });

  it("offers more values for a list slot after a comma, without the ones it holds", () => {
    const book = [
      { name: "bob", address: BOB, kind: "person" },
      { name: "alice", address: VOTE, kind: "person" },
    ];
    const listed = (text: string) => hintAt(text, text.length, testContext({ book }));
    for (const text of ["create multisig of bob,", "create multisig of bob, "]) {
      const hint = listed(text);
      expect(hint.active).toEqual({ kind: "slot", key: "members" });
      expect(hint.items.map((item) => [item.label, item.insert])).toEqual([
        ["alice", "alice needing "],
        ["6cuX…xSHy", `${VAULT} needing `],
      ]);
      expect(hint.rest).toBe("<members> needing <threshold> [options]");
    }

    const typing = listed("create multisig of bob, al");
    expect([typing.completion, typing.rest]).toEqual(["ice", " needing <threshold> [options]"]);
    expect(listed("create multisig of bob, alice needing ").active).toEqual({
      kind: "slot",
      key: "threshold",
    });
    expect(listed("label bob as friend kinds person, ").active).toEqual({
      kind: "slot",
      key: "kinds",
    });
  });

  it("completes a book label with a hyphen as the next value of a list after an address", () => {
    const book = [{ name: "solflare-main", address: VOTE, kind: "wallet" }];
    const text = `create multisig of ${BOB}, sol`;
    const hint = hintAt(text, text.length, testContext({ book }));
    expect(hint.active).toEqual({ kind: "slot", key: "members" });
    expect([hint.completion, hint.tab]).toEqual(["flare-main", "solflare-main needing "]);
  });

  it("names the slot at the caret, and an option's value after its words", () => {
    expect(at("burn ").header?.label).toBe("Amount");
    expect(at("send 1 usdc to bob memo ").header?.label).toBe("Memo");
  });

  it("lists the options once the template is whole, with what the wallet sends without each", () => {
    const hint = at("send 1 sol to bob ");
    expect(hint.items.map((item) => [item.label, item.detail])).toEqual([
      ["memo", "none"],
      ["via", "the one that applies"],
      ["none", "leave the options out"],
    ]);
    expect(at("send 1 sol to bob ").items.at(-1)?.insert).toBe("");
  });

  it("offers all and half of the held balance once the amount's mint is known", () => {
    const hint = hintAt("send  sol to bob", 5, testContext());
    expect(hint.items.map((item) => [item.label, item.insert])).toEqual([
      ["all", "all "],
      ["half", "0.75 "],
    ]);
    expect(hintAt("swap ", 5, testContext()).items).toEqual([]);
  });

  it("puts via first and in the ghost once the service finds several implementations", () => {
    const matches = new Map([
      [
        "chewing.glass/token.create",
        ["chewing.glass/splToken.create", "chewing.glass/token2022.create"],
      ],
    ]);
    const command = "create token Glass GLS with metadata https://a.b/t.json and mint 5 ";
    const hint = at(command, matches);
    expect(hint.items[0]?.label).toBe("via");
    expect(hint.rest).toBe("via <implementation>");
    expect(at(`${command}via `, matches).items.map((item) => item.label)).toEqual([
      "spl token",
      "token2022",
    ]);
  });

  it("lists an action that a keyword finds, after the verbs, and writes its verb", () => {
    const earn = at("earn");
    expect(earn.items.map((item) => [item.label, item.detail])).toEqual([
      ["deposit … … into …", "earn"],
    ]);
    expect(earn.tab).toBe("deposit ");

    const mint = at("mint");
    expect(mint.items.map((item) => item.word)).toEqual(
      expect.arrayContaining(["mint collectible", "create token"])
    );
    expect(mint.items.findIndex((item) => item.word === "create token")).toBeGreaterThan(
      mint.items.findIndex((item) => item.word === "mint collectible")
    );
  });

  it("lists each action that an implementation serves by the implementation's name", () => {
    const kamino = at("kamino");
    expect(kamino.items.map((item) => [item.word, item.detail])).toEqual(
      expect.arrayContaining([
        ["deposit", "kamino lend"],
        ["withdraw", "kamino lend"],
      ])
    );
    const lend = kamino.items.find(
      (item) => item.word === "deposit" && item.detail === "kamino lend"
    );
    expect(lend?.insert).toBe("deposit via kamino-lend ");
    expect(at("orca").items.map((item) => item.word)).toContain("swap");
  });
});
