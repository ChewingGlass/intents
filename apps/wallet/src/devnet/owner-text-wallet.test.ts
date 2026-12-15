import { derive } from "@intents/owner-keys/derive";
import { DEFAULT_DERIVATION_PATH } from "@intents/owner-keys/path";
import { mlDsa44PublicKey } from "@intents/owner-keys/signers/ml-dsa-44";
import { ml_dsa44 } from "@noble/post-quantum/ml-dsa.js";
import { getWallets } from "@wallet-standard/app";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  OwnerTextError,
  registerOwnerTextWallet,
  SIGN_OWNER_TEXT,
  type SignOwnerTextOutput,
} from "@/devnet/owner-text-wallet";
import { enroll } from "@/devnet/passkey-vault/vault";
import { installFakeIndexedDb } from "@/test/indexed-db";
import { TEST_MNEMONIC } from "@/test/owner-key";
import { installFakeAuthenticator } from "@/test/passkey";

const unlocked = vi.hoisted(() => ({ secrets: [] as Uint8Array[] }));

vi.mock("@/devnet/passkey-vault/vault", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/devnet/passkey-vault/vault")>();

  return {
    ...actual,
    unlock: async (name: string) => {
      const result = await actual.unlock(name);
      if (result.kind === "unlocked") unlocked.secrets.push(result.secret);

      return result;
    },
  };
});

const VAULT = "wallet-test-vault";
const WALLET = "Test post-quantum key";
const TEXT = "chewing.glass/system.token.transfer@1.0.0\n\ntransfer 0.5 SOL";

const seed = derive(TEST_MNEMONIC, "ML-DSA-44", DEFAULT_DERIVATION_PATH);
const key = mlDsa44PublicKey(seed);
const encode = (text: string) => new TextEncoder().encode(text);

let unregister: () => void;
let authenticator: ReturnType<typeof installFakeAuthenticator>;
const confirm = vi.fn(async (_texts: readonly string[]) => true);

beforeEach(async () => {
  unlocked.secrets = [];
  confirm.mockClear();
  confirm.mockResolvedValue(true);
  installFakeIndexedDb();
  authenticator = installFakeAuthenticator({ prf: "at-create", backupEligible: false });
  await enroll(VAULT, Uint8Array.from(seed));
  unregister = registerOwnerTextWallet({
    name: WALLET,
    vaultName: VAULT,
    identity: key.identity,
    confirm,
  });
});

afterEach(() => {
  unregister();
  vi.unstubAllGlobals();
});

function registered() {
  const wallet = getWallets()
    .get()
    .find((candidate) => candidate.name === WALLET);
  if (wallet === undefined) throw new Error("The wallet is not registered.");

  return wallet;
}

async function signOwnerText(...messages: Uint8Array[]): Promise<SignOwnerTextOutput[]> {
  const wallet = registered();
  const feature = wallet.features[SIGN_OWNER_TEXT];
  const account = wallet.accounts[0];
  if (typeof feature !== "object" || feature === null || account === undefined)
    throw new Error("No feature or account.");

  const signOwnerText: unknown = Reflect.get(feature, "signOwnerText");
  if (typeof signOwnerText !== "function") throw new Error("No signOwnerText.");

  return signOwnerText(...messages.map((message) => ({ account, message })));
}

describe("the owner text wallet", () => {
  it("registers only intents:signOwnerText and not solana:signMessage", () => {
    const features = Object.keys(registered().features).filter(
      (name) => name !== "standard:connect" && name !== "standard:events"
    );

    expect(features).toEqual([SIGN_OWNER_TEXT]);
    expect(registered().accounts[0]?.features).toEqual([SIGN_OWNER_TEXT]);
  });

  it("signs the text with the key of the seed", async () => {
    const [signed] = await signOwnerText(encode(TEXT));

    expect(signed?.kind).toBe(1);
    expect(signed?.signedMessage).toEqual(encode(TEXT));
    expect(
      ml_dsa44.verify(signed?.signature ?? new Uint8Array(), encode(TEXT), key.publicKey)
    ).toBe(true);
    expect(confirm).toHaveBeenCalledWith([TEXT]);
  });

  it("unlocks once for several texts and erases the seed", async () => {
    const signed = await signOwnerText(encode(TEXT), encode("second"));

    expect(signed).toHaveLength(2);
    expect(authenticator.get).toHaveBeenCalledTimes(1);
    expect(unlocked.secrets).toHaveLength(1);
    expect(unlocked.secrets[0]?.every((byte) => byte === 0)).toBe(true);
  });

  it("signs nothing and asks for no passkey when the owner declines the text", async () => {
    confirm.mockResolvedValue(false);

    await expect(signOwnerText(encode(TEXT))).rejects.toMatchObject({
      refusal: { kind: "declined" },
    });
    expect(authenticator.get).not.toHaveBeenCalled();
  });

  it("returns an error and signs nothing when the passkey prompt is cancelled", async () => {
    authenticator.get.mockRejectedValueOnce(new DOMException("denied", "NotAllowedError"));

    const failure = await signOwnerText(encode(TEXT)).catch((error: unknown) => error);

    expect(failure).toBeInstanceOf(OwnerTextError);
    expect(failure).toMatchObject({ refusal: { kind: "cancelled" } });
    expect(unlocked.secrets).toHaveLength(0);
  });

  it("refuses bytes that are not UTF-8 text", async () => {
    await expect(signOwnerText(Uint8Array.of(0xff, 0xfe))).rejects.toMatchObject({
      refusal: { kind: "invalid-text" },
    });
    expect(confirm).not.toHaveBeenCalled();
  });

  it("refuses a seed that is not the key of the registered identity", async () => {
    unregister();
    unregister = registerOwnerTextWallet({
      name: WALLET,
      vaultName: VAULT,
      identity: new Uint8Array(32),
      confirm,
    });

    await expect(signOwnerText(encode(TEXT))).rejects.toMatchObject({
      refusal: { kind: "wrong-passkey" },
    });
    expect(unlocked.secrets[0]?.every((byte) => byte === 0)).toBe(true);
  });
});
