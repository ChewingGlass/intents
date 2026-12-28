import { base58 } from "@intents/client/encoding";
import { derive } from "@intents/owner-keys/derive";
import { DEFAULT_DERIVATION_PATH } from "@intents/owner-keys/path";
import {
  mlDsa44PublicKey,
  mlDsa44Sign,
  OWNER_ML_DSA_44,
} from "@intents/owner-keys/signers/ml-dsa-44";
import { getWallets } from "@wallet-standard/app";
import type { Wallet, WalletAccount } from "@wallet-standard/base";
import { afterEach, describe, expect, it } from "vitest";
import { OWNER_ED25519 } from "@/devnet/owner";

import { SIGN_OWNER_TEXT, type SignOwnerTextInput } from "@/devnet/owner-text-wallet";
import { type OwnerConnection, ownerOf } from "@/devnet/wallets";
import { TEST_MNEMONIC } from "@/test/owner-key";

const NAME = "Owner text test wallet";
const TEXT = "chewing.glass/system.token.transfer@1.0.0\n\ntransfer 0.5 SOL";
const seed = derive(TEST_MNEMONIC, "ML-DSA-44", DEFAULT_DERIVATION_PATH);
const key = mlDsa44PublicKey(seed);
const sign = (message: Uint8Array) =>
  mlDsa44Sign(seed, [message]).signed[0]?.signature ?? new Uint8Array();
const encode = (text: string) => new TextEncoder().encode(text);

type Answer = (input: SignOwnerTextInput) => unknown;

const signs: Answer = ({ message }) => ({
  kind: key.kind,
  signature: sign(message),
  signedMessage: message,
});

let unregister: (() => void) | null = null;

afterEach(() => {
  unregister?.();
  unregister = null;
});

/// Registers a wallet with only `intents:signOwnerText`, whose feature names `kind`, and returns
/// its connection as the plugin reports it.
function connectOwnerTextWallet(kind: unknown, answer: Answer = signs): OwnerConnection {
  const account: WalletAccount = {
    address: base58(key.identity),
    publicKey: key.identity,
    chains: ["solana:devnet"],
    features: [SIGN_OWNER_TEXT],
  };
  const wallet: Wallet = {
    version: "1.0.0",
    name: NAME,
    icon: "data:image/svg+xml;base64,",
    chains: ["solana:devnet"],
    accounts: [account],
    features: {
      [SIGN_OWNER_TEXT]: {
        version: "1.0.0",
        kind,
        signOwnerText: async (...inputs: SignOwnerTextInput[]) => inputs.map(answer),
      },
    },
  };
  unregister = getWallets().register(wallet);

  return {
    account: { address: account.address, publicKey: account.publicKey },
    wallet: { name: NAME, features: [SIGN_OWNER_TEXT] },
    signer: null,
  };
}

describe("ownerOf with intents:signOwnerText", () => {
  it("signs the raw text as the kind that the feature names", async () => {
    const owner = ownerOf(connectOwnerTextWallet(OWNER_ML_DSA_44));
    const signed = await owner.sign(TEXT);

    expect(owner.kind).toBe(OWNER_ML_DSA_44);
    expect(owner.identity).toEqual(key.identity);
    expect(owner.address).toBe(base58(key.identity));
    expect(owner.signOwnTransaction).toBeNull();
    expect(signed.signedMessage).toEqual(encode(TEXT));
    expect(signed.signature).toHaveLength(2420);
  });

  it("refuses a feature that names no kind that the page knows", () => {
    expect(() => ownerOf(connectOwnerTextWallet(7))).toThrow(
      `${NAME} names no owner kind that the page knows`
    );
  });

  it("refuses a signature of another kind than the feature names", async () => {
    const owner = ownerOf(
      connectOwnerTextWallet(OWNER_ML_DSA_44, (input) => ({ ...Object(signs(input)), kind: 0 }))
    );

    await expect(owner.sign(TEXT)).rejects.toThrow(
      `${NAME} signed with another kind of key than the owner's`
    );
  });

  it("refuses an envelope of the text, because only the raw-text form exists", async () => {
    const enveloped = Uint8Array.from([0xff, ...encode("solana offchain"), ...encode(TEXT)]);
    const owner = ownerOf(
      connectOwnerTextWallet(OWNER_ML_DSA_44, () => ({
        kind: key.kind,
        signature: sign(enveloped),
        signedMessage: enveloped,
      }))
    );

    await expect(owner.sign(TEXT)).rejects.toThrow(
      `${NAME} signed something other than the message, so Bunker did not send it.`
    );
  });
});

describe("ownerOf with solana:signMessage", () => {
  it("signs as an Ed25519 owner and keeps the bytes that the wallet signed", async () => {
    const key = new Uint8Array(32).fill(4);
    const account: WalletAccount = {
      address: base58(key),
      publicKey: key,
      chains: ["solana:devnet"],
      features: ["solana:signMessage"],
    };
    const signature = new Uint8Array(64).fill(9);
    unregister = getWallets().register({
      version: "1.0.0",
      name: NAME,
      icon: "data:image/svg+xml;base64,",
      chains: ["solana:devnet"],
      accounts: [account],
      features: {
        "solana:signMessage": {
          version: "1.0.0",
          signMessage: async ({ message }: { message: Uint8Array }) => [
            { signature, signedMessage: message },
          ],
        },
      },
    });

    const owner = ownerOf({
      account: { address: account.address, publicKey: key },
      wallet: { name: NAME, features: ["solana:signMessage"] },
      signer: null,
    });

    expect(owner.kind).toBe(OWNER_ED25519);
    expect(owner.address).toBe(base58(key));
    expect(await owner.sign(TEXT)).toEqual({ signature, signedMessage: encode(TEXT) });
  });
});
