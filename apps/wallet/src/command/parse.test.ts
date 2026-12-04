import { describe, expect, it } from "vitest";

import type { Scope } from "@/command/grammar";
import { commandText, parse } from "@/command/parse";
import { wordsOf } from "@/command/words";
import { actionOf, EMPTY_SLOTS, type MultisigAccount, type WalletState } from "@/data";
import { offeredWallet } from "@/test/definitions";
import { BOB, COIN_MINT, VOTE } from "@/test/wallet";
import { TOKEN_2022_PROGRAM, TOKENS } from "@/tokens";

const WALLET: Scope = { kind: "wallet" };

const read = (text: string, wallet = offeredWallet(), scope: Scope = WALLET) =>
  parse(wordsOf(text), wallet, scope);

const MULTISIG: MultisigAccount = {
  name: "team",
  address: BOB,
  vault: BOB,
  members: [],
  threshold: 2,
  holdings: [],
  proposals: [
    {
      index: 3,
      stored: "vault",
      effect: { kind: "transfer", amount: 5, token: "USDC", recipient: BOB },
      approvals: [],
    },
  ],
};

const STAKED: WalletState = offeredWallet({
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
const MINTABLE = offeredWallet({ mintable: [{ mint: COIN_MINT, program: TOKEN_2022_PROGRAM }] });

describe("parse", () => {
  it("reads a send into its slots", () => {
    const parsed = read("send 5 usdc to bob");
    expect(parsed.action?.id).toBe("send");
    expect(parsed.slots).toMatchObject({ amount: "5", token: "USDC", recipient: "bob" });
    expect(parsed.roles.map((role) => role.kind)).toEqual(["verb", "slot", "slot", "word", "slot"]);
  });

  it("keeps an address in the case it was typed", () => {
    expect(read(`send 0.001 sol to ${BOB}`).slots).toMatchObject({
      amount: "0.001",
      token: "SOL",
      recipient: BOB,
    });
  });

  it("skips filler words that the command leaves out", () => {
    expect(read("stake 1 jito").slots).toMatchObject({ amount: "1", stakeWith: "Jito" });
    expect(read("send usdc to bob").slots).toMatchObject({ token: "USDC", recipient: "bob" });
  });

  it("ignores a filler word typed twice", () => {
    expect(read("send 5 usdc to to bob").slots.recipient).toBe("bob");
  });

  it("fills the next slot with a word it does not know, so its problem shows", () => {
    expect(read("send 5 usdc to carol").slots.recipient).toBe("carol");
  });

  it("names a validator by its vote address", () => {
    const validator = offeredWallet().validators[0]?.name;
    expect(read(`stake 1 with ${VOTE}`).slots.stakeWith).toBe(validator);
  });

  it("reads a swap and its venue", () => {
    expect(read("swap 1 sol devusdc via orca").slots).toMatchObject({
      amount: "1",
      token: "SOL",
      toToken: "devUSDC",
      provider: "Orca",
    });
  });

  it("reads a vault of two words, its first word, or its key", () => {
    expect(read("deposit 5 usdc into vault kamino lend").slots.provider).toBe("Kamino Lend");
    expect(read("deposit 5 usdc kamino").slots.provider).toBe("Kamino Lend");
    expect(read("deposit 5 usdc into vault kamino-lend").slots.provider).toBe("Kamino Lend");
  });

  it("reads a verb only as a whole phrase", () => {
    expect(read('create "Bunker Coin" BNKR').action).toBeNull();
    expect(
      read('create token "Bunker Coin" BNKR and mint 1000000 via token-2022').slots
    ).toMatchObject({
      name: "Bunker Coin",
      symbol: "BNKR",
      amount: "1000000",
      provider: "Token-2022",
    });
  });

  it("tells minting a token from minting a collectible", () => {
    const parsed = read(`mint token 5 glas to ${BOB}`, MINTABLE);
    expect(parsed.action?.id).toBe("mintToken");
    expect(parsed.slots).toMatchObject({ amount: "5", token: "GLAS", recipient: BOB });
    expect(read("mint 5 glas", MINTABLE).action).toBeNull();
    const collectible = read('mint collectible "Name" via metaplex core', MINTABLE);
    expect(collectible.action?.id).toBe("mint");
    expect(collectible.slots).toMatchObject({ name: "Name", provider: "Metaplex Core" });
  });

  it("reads an unstake of a position", () => {
    expect(read("deactivate stake in stakeA", STAKED).slots.position).toBe("stakeA");
  });

  it("reads a vote on a proposal in a multisig", () => {
    const wallet = offeredWallet({ multisigs: [MULTISIG] });
    const scope: Scope = { kind: "multisig", name: "team" };
    expect(read("approve transaction #3", wallet, scope).slots).toMatchObject({
      proposal: "3",
      multisig: "team",
    });
    expect(read("execute transaction 3", wallet, scope).slots.proposal).toBe("3");
  });

  it("names an address in the label book", () => {
    const parsed = read(`label ${BOB} as "dev wallet"`);
    expect(parsed.action?.id).toBe("contact");
    expect(parsed.slots).toMatchObject({ recipient: BOB, label: "dev wallet" });
  });

  it("reads a registry action into its inputs, with addresses for names", () => {
    const forget = read("forget labels of bob");
    expect(forget.action?.id).toBe("generic");
    expect(forget.slots.values).toEqual({ addresses: BOB });
    expect(read("shield 5 usdc").slots.values).toEqual({ amount: "5", mint: TOKENS.USDC.mint });
  });
});

describe("commandText", () => {
  const roundTrip = (text: string, wallet = offeredWallet()) => {
    const parsed = read(text, wallet);
    if (parsed.action === null) throw new Error(`no action in ${text}`);
    return read(commandText(parsed.action, parsed.slots, wallet, WALLET), wallet).slots;
  };

  it("writes slots back as a command that reads the same", () => {
    for (const text of [
      "send 5 usdc to bob",
      `stake 1 with ${VOTE}`,
      "deposit 5 usdc into vault kamino lend",
      'create token "Bunker Coin" BNKR and mint 1000000 via spl token',
      'mint collectible "Name" via metaplex core',
      "forget labels of bob",
    ]) {
      expect(roundTrip(text)).toEqual(read(text).slots);
    }
  });

  it("leaves out an empty slot", () => {
    const slots = { ...EMPTY_SLOTS, token: "SOL", toToken: "GLAS" };
    expect(commandText(actionOf("swap"), slots, offeredWallet(), WALLET)).toBe("swap SOL GLAS ");
  });
});
