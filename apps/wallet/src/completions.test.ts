import { describe, expect, it } from "vitest";

import { complete, predict } from "@/completions";
import { BOB, COIN_MINT, testWallet } from "@/test/wallet";
import { TOKEN_2022_PROGRAM } from "@/tokens";

const WALLET = { kind: "wallet" } as const;

describe("complete", () => {
  it("fills two tokens in the order typed", () => {
    const [swap] = complete("swap 1 sol for usdc", testWallet(), WALLET);
    expect(swap?.slots).toMatchObject({ amount: "1", token: "SOL", toToken: "USDC" });
  });

  it("reads `buy` as a swap that receives the named coin", () => {
    const [buy] = complete("buy glas", testWallet(), WALLET);
    expect(buy?.action.id).toBe("swap");
    expect(buy?.slots).toMatchObject({ toToken: "GLAS" });
  });

  it("fills nothing that the words do not name", () => {
    const [send] = complete("send", testWallet(), WALLET);
    expect(send?.slots).not.toHaveProperty("token");
    expect(send?.slots).not.toHaveProperty("recipient");
  });

  it("lists the actions that take a token named first", () => {
    const ids = complete("usdc", testWallet(), WALLET).map((completion) => completion.action.id);
    expect(ids).toEqual(["send", "swap", "deposit", "withdraw"]);
  });

  it("reads a pair of tokens as a swap", () => {
    const completions = complete("sol to usdc", testWallet(), WALLET);
    expect(completions.map((completion) => completion.action.id)).toEqual(["swap", "stake"]);
    expect(completions[0]?.slots).toMatchObject({ token: "SOL", toToken: "USDC" });
  });

  it("reads a contact as a send to them", () => {
    const [send, ...rest] = complete("bob", testWallet(), WALLET);
    expect(send?.action.id).toBe("send");
    expect(send?.slots).toMatchObject({ recipient: "bob" });
    expect(rest).toEqual([]);
  });

  it("lists a provider's actions", () => {
    const ids = complete("kamino", testWallet(), WALLET).map((completion) => completion.action.id);
    expect(ids).toEqual(["deposit", "withdraw"]);
  });

  it("falls back to the actions that take any slot a word names", () => {
    const completions = complete("jito", testWallet(), WALLET);
    const stake = completions.find((completion) => completion.action.id === "stake");
    const send = completions.find((completion) => completion.action.id === "send");
    expect(stake?.slots).toEqual({ stakeWith: "Jito" });
    expect(send?.slots).toEqual({ token: "JitoSOL" });
  });
});

describe("complete a typed sentence", () => {
  it("fills every slot of a whole sentence in one completion", () => {
    const completions = complete("send 5 usdc to bob", testWallet(), WALLET);
    expect(completions).toHaveLength(1);
    expect(completions[0]?.slots).toEqual({ amount: "5", token: "USDC", recipient: "bob" });
    expect(completions[0]?.label).toBe("Send 5 USDC to bob");
  });

  it("reads a typed address as the recipient", () => {
    const [send] = complete(`send 1 sol to ${BOB}`, testWallet(), WALLET);
    expect(send?.slots).toMatchObject({ recipient: BOB });
  });
});

describe("predict", () => {
  const wallet = testWallet({
    book: [...testWallet().book, { name: "alice", address: BOB, kind: "person" }],
  });
  const text = (query: string) => predict(query, wallet, WALLET)?.text;

  it("completes a verb, then asks for an amount", () => {
    expect(text("se")).toBe("nd");
    expect(predict("send", wallet, WALLET)).toEqual({ text: " ", hint: "amount" });
    expect(predict("send ", wallet, WALLET)).toEqual({ text: "", hint: "amount" });
  });

  it("completes a token after an amount, from the holdings first", () => {
    expect(text("send 5 u")).toBe("sdc");
    expect(text("send 5 ")).toBe("sol");
    expect(text("send 5")).toBe(" sol");
  });

  it("offers the fixed word that follows a slot", () => {
    expect(text("send 5 usdc")).toBe(" to ");
    expect(text("send 5 usdc ")).toBe("to ");
    expect(text("stake 1")).toBe(" sol with ");
  });

  it("completes a contact after `to`", () => {
    expect(text("send 5 usdc to a")).toBe("lice");
    expect(text("send 5 usdc to ")).toBe("bob");
  });

  it("completes a pool after `with` and a provider after `on`", () => {
    expect(text("stake 1 with j")).toBe("ito");
    expect(text("stake 1 sol with ma")).toBe("rinade");
    expect(text("swap 1 sol for usdc on o")).toBe("rca");
    expect(text("earn 5 usdc with k")).toBe("amino lend");
  });

  it("predicts nothing once the sentence is whole", () => {
    expect(predict("send 5 usdc to bob", wallet, WALLET)).toBeNull();
  });

  it("keeps the case of a choice once the query holds a capital", () => {
    expect(text("Send 5 u")).toBe("SDC");
  });

  it("completes a word without a verb", () => {
    expect(text("jit")).toBe("osol");
    expect(text("sol to us")).toBe("dc");
  });

  it("reads `create token` as a new token, not a launch", () => {
    const ids = complete("create token", testWallet(), WALLET).map(
      (completion) => completion.action.id
    );
    expect(ids).toEqual(["createToken"]);
  });

  it("mints more of a token whose mint authority is the vault", () => {
    const wallet = testWallet({ mintable: [{ mint: COIN_MINT, program: TOKEN_2022_PROGRAM }] });
    const mint = complete("mint 5 glas to bob", wallet, WALLET).find(
      (completion) => completion.action.id === "mintToken"
    );
    expect(mint?.slots).toMatchObject({ amount: "5", token: "GLAS", recipient: "bob" });
  });
});
