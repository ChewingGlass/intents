// @vitest-environment jsdom

import { derive } from "@intents/owner-keys/derive";
import { parseMnemonic } from "@intents/owner-keys/mnemonic";
import { DEFAULT_DERIVATION_PATH } from "@intents/owner-keys/path";
import { ml_dsa44 } from "@noble/post-quantum/ml-dsa.js";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { getWallets } from "@wallet-standard/app";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { PasskeySync, VaultFailure } from "@/devnet/passkey-vault/failure";
import { Onboarding } from "@/onboarding/Onboarding";
import { enrollOwnerKey, forgetOwnerKey, OWNER_WALLET_NAME } from "@/onboarding/owner-key";
import { installDomStubs } from "@/test/dom";
import { type FakeIndexedDb, installFakeIndexedDb } from "@/test/indexed-db";
import { TEST_MNEMONIC } from "@/test/owner-key";

type Enrollment = { kind: "enrolled"; credentialId: Uint8Array; sync: PasskeySync };

const vault = vi.hoisted(() => ({
  /// A copy of each secret at the moment that `enroll` received it.
  enrolledSeeds: [] as Uint8Array[],
  /// The secret objects themselves, which the page must erase.
  enrolledSecrets: [] as Uint8Array[],
  outcome: { kind: "enrolled", credentialId: new Uint8Array(32), sync: "synced" } as
    | Enrollment
    | VaultFailure,
}));

vi.mock("@/devnet/passkey-vault/vault", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/devnet/passkey-vault/vault")>();

  return {
    ...actual,
    enroll: async (_name: string, secret: Uint8Array) => {
      vault.enrolledSeeds.push(Uint8Array.from(secret));
      vault.enrolledSecrets.push(secret);

      return vault.outcome;
    },
    forgetVault: async () => true,
  };
});

/// The wallet route of the last step. The open fails `openFailures` times.
const chain = vi.hoisted(() => ({
  opens: 0,
  openFailures: 0,
  owner: "owner",
  /// The scope choice that each open received.
  choices: [] as unknown[],
  refusal: null as string | null,
}));

/// The page names the owner with `base58` before it connects, so the last answer is the owner.
vi.mock("@intents/client/encoding", async (importOriginal) => {
  const real = await importOriginal<typeof import("@intents/client/encoding")>();

  return {
    ...real,
    base58: (bytes: Uint8Array) => {
      chain.owner = real.base58(bytes);

      return chain.owner;
    },
  };
});

vi.mock("@/devnet/ml-dsa-44-wallet", () => ({
  openPostQuantumWallet: async (owner: { address: string }, _key: Uint8Array, choice: unknown) => {
    chain.opens++;
    chain.choices.push(choice);
    if (chain.refusal !== null) throw new Error(chain.refusal);
    if (chain.openFailures > 0) {
      chain.openFailures--;
      throw new Error("The wallet's account has not appeared yet.");
    }

    return { owner: owner.address };
  },
}));

vi.mock("@/devnet/catalog", async () => {
  const { CATALOG } = await import("@/test/catalog");
  return { useCatalog: () => ({ data: CATALOG, isPending: false, isError: false }) };
});
vi.mock("@/devnet/wallets", () => ({
  walletClient: { wallet: { getState: () => ({ wallets: [{ name: "Post-quantum key" }] }) } },
  connectWallet: async (wallet: { name: string }) => ({
    wallet: { name: wallet.name },
    kind: 1,
    identity: new Uint8Array(32),
    address: chain.owner,
    sign: async () => ({ signature: new Uint8Array(), signedMessage: new Uint8Array() }),
    signOwnTransaction: null,
  }),
}));

let storage: FakeIndexedDb;

beforeEach(() => {
  chain.opens = 0;
  chain.openFailures = 0;
  chain.choices = [];
  chain.refusal = null;
  vault.enrolledSeeds = [];
  vault.enrolledSecrets = [];
  vault.outcome = { kind: "enrolled", credentialId: new Uint8Array(32), sync: "synced" };
  installDomStubs();
  storage = installFakeIndexedDb();
  localStorage.clear();
});

afterEach(async () => {
  cleanup();
  await forgetOwnerKey();
  vi.unstubAllGlobals();
});

function renderOnboarding(onClose = vi.fn()) {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Onboarding start="choose" onClose={onClose} />
    </QueryClientProvider>
  );

  return onClose;
}

const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

const shownWords = (): string[] =>
  within(screen.getByRole("list", { name: "Recovery phrase" }))
    .getAllByRole("listitem")
    .map((item) => item.lastElementChild?.textContent ?? "");

function seedOf(words: readonly string[]): Uint8Array {
  return derive(parseMnemonic(words.join(" ")), "ML-DSA-44", DEFAULT_DERIVATION_PATH);
}

/// Everything that the page wrote to IndexedDB and localStorage, as text.
function storedText(records: FakeIndexedDb): string {
  return [...storedNames(records), ...storedValues(records)].join("\n");
}

function storedNames(records: FakeIndexedDb): string[] {
  return [...Object.keys(localStorage), ...records.records.keys()];
}

function storedValues(records: FakeIndexedDb): string[] {
  const local = Object.keys(localStorage).map((key) => localStorage.getItem(key) ?? "");

  return [...local, ...[...records.records.values()].map(describeValue)];
}

/// The mnemonic words that the stored values hold as whole words. A record name such as
/// `owner-identity` can hold a BIP39 word such as "owner", so only the values count, and a name
/// counts only when it holds two words of the phrase in order.
function storedPhraseWords(records: FakeIndexedDb, words: readonly string[]): string[] {
  const stored = new Set(storedValues(records).flatMap((value) => value.match(/[a-z]+/g) ?? []));
  const pairs = words.slice(1).map((word, index) => `${words[index]} ${word}`);
  const names = storedNames(records).map((name) => (name.match(/[a-z]+/g) ?? []).join(" "));

  return [
    ...words.filter((word) => stored.has(word)),
    ...pairs.filter((pair) => names.some((name) => name.includes(pair))),
  ];
}

function describeValue(value: unknown): string {
  if (value instanceof Uint8Array)
    return new TextDecoder().decode(value) + Array.from(value).join(",");
  if (typeof value === "object" && value !== null)
    return Object.values(value).map(describeValue).join("|");

  return String(value);
}

describe("the create flow", () => {
  it("copies the 24 words in order", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { ...navigator, clipboard: { writeText } });
    renderOnboarding();
    click("Create");

    click("Copy");
    await screen.findByRole("button", { name: "Copied" });

    expect(writeText).toHaveBeenCalledWith(shownWords().join(" "));
    vi.unstubAllGlobals();
  });

  it("shows 24 words once, requires the saved box, enrolls the seed and clears the words", async () => {
    renderOnboarding();
    click("Create");

    const words = shownWords();
    expect(words).toHaveLength(24);

    const next = screen.getByRole("button", { name: "Continue" });
    expect((next as HTMLButtonElement).disabled).toBe(true);

    fireEvent.click(screen.getByRole("checkbox", { name: "I saved these 24 words" }));
    expect((next as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(next);

    expect(screen.queryByRole("list", { name: "Recovery phrase" })).toBeNull();
    click("Create passkey");
    await screen.findByText("Your passkey syncs to other devices");

    expect(vault.enrolledSeeds).toHaveLength(1);
    expect(Array.from(vault.enrolledSeeds[0] ?? [])).toEqual(Array.from(seedOf(words)));
    expect(vault.enrolledSecrets[0]?.every((byte) => byte === 0)).toBe(true);
    expect(document.body.textContent).not.toContain(words.join(" "));

    expect(storedPhraseWords(storage, words)).toEqual([]);
    expect(
      getWallets()
        .get()
        .map((wallet) => wallet.name)
    ).toContain(OWNER_WALLET_NAME);
  });

  it("connects the key and opens the wallet, and a retry after a failed open goes on", async () => {
    chain.openFailures = 1;
    const onClose = renderOnboarding();
    click("Create");
    fireEvent.click(screen.getByRole("checkbox", { name: "I saved these 24 words" }));
    click("Continue");
    click("Create passkey");
    await screen.findByText("Open your bunker");

    click("Open bunker");
    await screen.findByText("Open the bunker failed");
    expect(screen.queryByRole("list", { name: "Open your bunker" })).toBeNull();

    click("Try again");
    await screen.findByRole("button", { name: "Go to your bunker" });
    expect(screen.getByRole("status").textContent).toBe("Your bunker is open.");
    expect(chain.opens).toBe(2);

    click("Go to your bunker");
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("moves the focus to the title of each new step", async () => {
    renderOnboarding();
    click("Create");
    fireEvent.click(screen.getByRole("checkbox", { name: "I saved these 24 words" }));
    click("Continue");
    expect(document.activeElement?.textContent).toBe("Protect the key with a passkey");

    click("Create passkey");
    await screen.findByText("Open your bunker");
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Open your bunker"));
  });

  async function reachTheOpenStep() {
    renderOnboarding();
    click("Create");
    fireEvent.click(screen.getByRole("checkbox", { name: "I saved these 24 words" }));
    click("Continue");
    click("Create passkey");
    await screen.findByText("Open your bunker");
  }

  const pickScope = (name: string) => {
    fireEvent.click(screen.getByText("Advanced"));
    fireEvent.click(screen.getByRole("radio", { name }));
  };

  it("opens with the default scope unless the person picks another", async () => {
    await reachTheOpenStep();
    expect(screen.getByText(/From the start, your bunker can use chewing.glass/)).toBeTruthy();

    click("Open bunker");
    await screen.findByRole("button", { name: "Go to your bunker" });

    expect(chain.choices).toEqual([{ kind: "default" }]);
  });

  it("starts custom entries from the defaults and refuses a list that strands the bunker", async () => {
    await reachTheOpenStep();
    pickScope("Write the rules");
    expect(screen.getByText("org:solana.org")).toBeTruthy();

    click("Remove org:chewing.glass");
    expect(screen.getByRole("alert").textContent).toContain("scope.widen");
    expect(
      (screen.getByRole("button", { name: "Open bunker" }) as HTMLButtonElement).disabled
    ).toBe(true);

    fireEvent.change(screen.getByLabelText("Rule to add"), { target: { value: "org:ore.com" } });
    click("Add");
    fireEvent.change(screen.getByLabelText("Rule to add"), {
      target: { value: "org:chewing.glass" },
    });
    click("Add");
    click("Open bunker");
    await screen.findByRole("button", { name: "Go to your bunker" });

    expect(chain.choices).toEqual([
      { kind: "custom", entries: ["org:solana.org", "org:ore.com", "org:chewing.glass"] },
    ]);
  });

  it("opens under a pasted scope address and shows the refusal of a missing scope", async () => {
    chain.refusal = "The scope account does not exist.";
    await reachTheOpenStep();
    pickScope("Join a list that someone else controls");
    expect(
      (screen.getByRole("button", { name: "Open bunker" }) as HTMLButtonElement).disabled
    ).toBe(true);

    fireEvent.change(screen.getByLabelText("Address of the list"), {
      target: { value: "ScopeAddress" },
    });
    click("Open bunker");
    await screen.findByText("The scope account does not exist.");

    expect(chain.choices).toEqual([{ kind: "existing", address: "ScopeAddress" }]);
  });

  it("states that a device-bound passkey does not sync", async () => {
    vault.outcome = { kind: "enrolled", credentialId: new Uint8Array(32), sync: "device-bound" };
    renderOnboarding();
    click("Create");
    fireEvent.click(screen.getByRole("checkbox", { name: "I saved these 24 words" }));
    click("Continue");
    click("Create passkey");

    await screen.findByText("Your passkey stays on this device");
  });

  it("keeps the words for a retry when the passkey prompt is cancelled", async () => {
    vault.outcome = { kind: "cancelled" };
    renderOnboarding();
    click("Create");
    const words = shownWords();
    fireEvent.click(screen.getByRole("checkbox", { name: "I saved these 24 words" }));
    click("Continue");
    click("Create passkey");
    await screen.findByText("The passkey prompt was cancelled. Nothing was saved.");

    vault.outcome = { kind: "enrolled", credentialId: new Uint8Array(32), sync: "synced" };
    click("Create passkey");
    await screen.findByText("Open your bunker");

    expect(Array.from(vault.enrolledSeeds[1] ?? [])).toEqual(Array.from(seedOf(words)));
  });
});

/// Every value inside `value`, depth first.
function nestedValues(value: unknown): unknown[] {
  if (value instanceof Uint8Array || typeof value !== "object" || value === null) return [value];

  return [value, ...Object.values(value).flatMap(nestedValues)];
}

describe("the enrolled key", () => {
  it("holds no signer, seed or secret key, only the public key and its identity", async () => {
    const enrolled = await enrollOwnerKey(TEST_MNEMONIC);
    if (enrolled.kind !== "enrolled") throw new Error(`not enrolled: ${enrolled.kind}`);

    const seed = derive(TEST_MNEMONIC, "ML-DSA-44", DEFAULT_DERIVATION_PATH);
    const { publicKey, secretKey } = ml_dsa44.keygen(seed);
    const values = nestedValues(enrolled);
    const sameBytes = (left: Uint8Array, right: Uint8Array) =>
      left.length === right.length && left.every((byte, index) => byte === right[index]);
    const byteValues = values.filter((value) => value instanceof Uint8Array);

    expect(values.some((value) => typeof value === "function")).toBe(false);
    expect(byteValues.some((bytes) => sameBytes(bytes, seed) || sameBytes(bytes, secretKey))).toBe(
      false
    );
    expect(Object.keys(enrolled.key).sort()).toEqual(["identity", "kind", "publicKey"]);
    expect(Array.from(enrolled.key.publicKey)).toEqual(Array.from(publicKey));
    expect(vault.enrolledSecrets[0]?.every((byte) => byte === 0)).toBe(true);
  });
});

describe("the restore flow", () => {
  const phrase = () => screen.getByRole("textbox") as HTMLTextAreaElement;
  const type = (text: string) => fireEvent.change(phrase(), { target: { value: text } });

  it("refuses words that are not a valid phrase", () => {
    renderOnboarding();
    click("Restore");

    type(`${"abandon ".repeat(24)}`);

    expect(screen.getByText(/not a valid recovery phrase/)).toBeTruthy();
    expect((screen.getByRole("button", { name: "Continue" }) as HTMLButtonElement).disabled).toBe(
      true
    );
  });

  it("derives the key of the words, enrolls a passkey, drops the words and opens the wallet", async () => {
    const onClose = renderOnboarding();
    click("Restore");
    type(`  ${TEST_MNEMONIC.replaceAll(" ", "\n")}  `);

    click("Continue");
    expect(screen.queryByRole("textbox")).toBeNull();
    click("Create passkey");
    await screen.findByText("Open your bunker");

    expect(Array.from(vault.enrolledSeeds[0] ?? [])).toEqual(
      Array.from(derive(TEST_MNEMONIC, "ML-DSA-44", DEFAULT_DERIVATION_PATH))
    );
    expect(document.body.textContent).not.toContain("abandon abandon");
    expect(storedText(storage)).not.toContain("abandon");
    await waitFor(() =>
      expect(
        getWallets()
          .get()
          .map((wallet) => wallet.name)
      ).toContain(OWNER_WALLET_NAME)
    );

    click("Open bunker");
    await screen.findByRole("button", { name: "Go to your bunker" });
    expect(chain.opens).toBe(1);

    click("Go to your bunker");
    expect(onClose).toHaveBeenCalledOnce();
  });
});
