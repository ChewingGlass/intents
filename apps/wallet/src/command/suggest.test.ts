import { describe, expect, it } from "vitest";

import type { Scope } from "@/command/grammar";
import { hintAt } from "@/command/suggest";
import type { MultisigAccount } from "@/data";
import { offeredWallet } from "@/test/definitions";
import { BOB, COIN_MINT, VOTE } from "@/test/wallet";
import { TOKEN_2022_PROGRAM } from "@/tokens";

const WALLET: Scope = { kind: "wallet" };

const hint = (text: string, wallet = offeredWallet(), scope: Scope = WALLET) =>
  hintAt(text, text.length, wallet, scope);
const labels = (text: string, wallet = offeredWallet(), scope: Scope = WALLET) =>
  hint(text, wallet, scope).items.map((item) => item.label);
const ghost = (text: string, wallet = offeredWallet()) => {
  const { completion, rest } = hint(text, wallet);
  return completion + rest;
};
const MINTABLE = offeredWallet({ mintable: [{ mint: COIN_MINT, program: TOKEN_2022_PROGRAM }] });

describe("verbs", () => {
  it("lists each action's phrase, with the action as the detail", () => {
    const first = hint("");
    expect(first.header).toEqual({ label: "Action", hint: "what to do" });
    expect(first.items.slice(0, 4).map((item) => [item.label, item.detail])).toEqual([
      ["send", "Send tokens"],
      ["label", "Name an address"],
      ["swap", "Swap tokens"],
      ["stake", "Stake SOL"],
    ]);
    expect(first.tab).toBeNull();
  });

  it("finds an action by a word of its title", () => {
    expect(labels("earn")).toEqual(["deposit"]);
  });

  it("writes the whole phrase when one action matches", () => {
    expect(hint("cr").tab).toBe("create token ");
    expect(hint("create t").tab).toBe("create token ");
    expect(ghost("cr")).toBe(
      "eate token <name> <symbol> and mint <amount> via <token program> [options]"
    );
  });

  it("writes the shared start when several actions match, and parses neither", () => {
    expect(labels("mint", MINTABLE)).toEqual(["mint token", "mint collectible"]);
    expect(hint("mint", MINTABLE).tab).toBe("mint ");
    expect(labels("mint ", MINTABLE)).toEqual(["mint token", "mint collectible"]);
  });
});

describe("Tab finishes the word at the caret and stops at the next input", () => {
  it("completes a token and writes the filler after it", () => {
    expect(hint("send 5 us").tab).toBe("usdc to ");
  });

  it("writes nothing for an empty input, and lists its suggestions", () => {
    const recipient = hint("send 5 usdc to ");
    expect(recipient.tab).toBeNull();
    expect(recipient.header).toEqual({ label: "Recipient", hint: "contact or address" });
    expect(recipient.items.map((item) => [item.label, item.detail])).toEqual([
      ["bob", "devn…MMkE"],
    ]);
  });

  it("ends free text with its filler words", () => {
    expect(hint("send 5").tab).toBe("5 ");
    expect(hint('create token "Box Coin" BOX').tab).toBe("BOX and mint ");
  });

  it("writes a missing filler before a value", () => {
    expect(hint("send 5 usdc b").tab).toBe("to bob ");
  });
});

describe("suggestions follow the slot at the caret", () => {
  it("offers tokens with what the vault holds", () => {
    const after = hint("send 5 ");
    expect(after.header).toEqual({ label: "Token", hint: "a token" });
    expect(after.items.map((item) => [item.label, item.detail])).toEqual([
      ["SOL", "1.5 held"],
      ["USDC", "20 held"],
      ["GLAS", "1,000 held"],
    ]);
  });

  it("names the amount's balance once the action says which token it spends", () => {
    const amount = hint("stake ");
    expect(amount.header?.label).toBe("Amount");
    expect(amount.header?.hint).toContain("holds 1.5 SOL");
    expect(amount.items).toEqual([]);
  });

  it("offers validators and pools for a stake", () => {
    const targets = hint("stake 1 with ").items;
    expect(targets.map((item) => item.label)).toEqual(["Validator vgcD…nWjG", "Marinade", "Jito"]);
    expect(targets[0]?.insert).toBe(`${VOTE} `);
  });

  it("offers the venues and vaults that fit the slots", () => {
    expect(labels("swap 1 sol devusdc via ")).toEqual(["Orca"]);
    expect(labels("deposit 5 usdc into ")).toEqual(["Kamino Lend"]);
    expect(labels('create token "Bunker Coin" BNKR and mint 100 via ')).toEqual([
      "Token-2022",
      "SPL Token",
    ]);
  });

  it("says a free text slot takes any text", () => {
    expect(hint("create token ").header).toEqual({
      label: "Name",
      hint: "any text, in quotes if it has spaces",
    });
  });

  it("offers the stakes for an unstake", () => {
    const wallet = offeredWallet({
      stakes: [
        {
          id: "stakeA",
          account: "stakeA",
          validator: `Validator ${VOTE}`,
          amount: 1,
          status: "active",
        },
      ],
    });
    expect(hint("unstake ", wallet).items.map((item) => [item.label, item.detail])).toEqual([
      ["1 SOL with Validator vgcD…nWjG", "active"],
    ]);
  });

  it("offers the mintable tokens for a mint", () => {
    expect(labels("mint token 5 ", MINTABLE)).toEqual(["GLAS"]);
  });

  it("offers open proposals in a multisig", () => {
    const multisig: MultisigAccount = {
      name: "team",
      address: BOB,
      vault: BOB,
      members: [],
      threshold: 2,
      holdings: [],
      proposals: [
        { index: 3, stored: "vault", effect: { kind: "addMember", member: BOB }, approvals: [] },
      ],
    };
    const scope: Scope = { kind: "multisig", name: "team" };
    const wallet = offeredWallet({ multisigs: [multisig] });
    expect(labels("", wallet, scope).slice(0, 4)).toEqual([
      "propose transaction",
      "approve transaction",
      "execute transaction",
      "propose adding",
    ]);
    expect(
      hint("approve transaction ", wallet, scope).items.map((item) => [item.label, item.detail])
    ).toEqual([["#3 add bob as a member", "0 of 2 approvals"]]);
  });

  it("offers contacts for a registry action's address input", () => {
    expect(labels("forget ")).toEqual(["bob"]);
  });
});

describe("ghost text", () => {
  it("completes the word, then shows the template with its filler words", () => {
    expect(ghost("se")).toBe("nd <amount> <token> to <recipient> [options]");
    expect(ghost("send 5 u")).toBe("sdc to <recipient> [options]");
    expect(ghost("send 5 usdc")).toBe(" to <recipient> [options]");
  });

  it("starts with the slot's placeholder after a space", () => {
    expect(ghost("send 5 usdc ")).toBe("to <recipient> [options]");
    expect(ghost("send 5 usdc to ")).toBe("<recipient> [options]");
    expect(ghost("send 5 ")).toBe("<token> to <recipient> [options]");
  });

  it("shows only the options once the template is whole", () => {
    expect(ghost("send 5 usdc to bob")).toBe(" [options]");
  });
});

describe("a token the vault does not hold", () => {
  it("still completes from every token, so its problem shows", () => {
    const wallet = offeredWallet({ holdings: [] });
    expect(hint("send 5 us", wallet).tab).toBe("usdc to ");
  });
});

describe("Tab after free text writes the fillers and stops at the next input", () => {
  it("after a name and a symbol, quoted or not", () => {
    expect(hint("create token Bunkr").tab).toBe("Bunkr ");
    expect(hint("create token Bunkr BNKR").tab).toBe("BNKR and mint ");
    expect(hint('create token "Bunkr Coin" BNKR').tab).toBe("BNKR and mint ");
    expect(hint('create token "Bunkr Coin"').tab).toBe('"Bunkr Coin" ');
  });

  it("closes a quote that is still open", () => {
    expect(hint('create token "Bunkr Coin').tab).toBe('"Bunkr Coin" ');
  });

  it("before a via", () => {
    expect(hint("create token Bunkr BNKR and mint 100").tab).toBe("100 via ");
    expect(hint("mint collectible Box").tab).toBe("Box via ");
  });
});

describe("options", () => {
  const whole = 'create token "Box" BOX and mint 1000 via token-2022 ';

  it("are offered once the template is whole, each with its default", () => {
    const options = hint(whole);
    expect(options.header?.label).toBe("Options");
    expect(options.items.map((item) => [item.label, item.detail])).toEqual([
      ["decimals", "6"],
      ["mint authority", "your vault"],
      ["freeze authority", "none"],
    ]);
    expect(ghost('create token "Box" BOX and mint 1000 via token-2022')).toBe(" [options]");
  });

  it("offer contacts and none for an optional address", () => {
    const value = hint(`${whole}freeze authority `);
    expect(value.header).toEqual({
      label: "Freeze authority",
      hint: "contact or address, or none",
    });
    expect(value.items.map((item) => item.label)).toEqual(["none", "bob"]);
  });

  it("leave the list for a set option", () => {
    expect(labels(`${whole}decimals 9 `)).toEqual(["mint authority", "freeze authority"]);
  });
});
