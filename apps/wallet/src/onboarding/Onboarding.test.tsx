// @vitest-environment jsdom

import { derive } from "@sdp/owner-keys/derive";
import { parseMnemonic } from "@sdp/owner-keys/mnemonic";
import { DEFAULT_DERIVATION_PATH } from "@sdp/owner-keys/path";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { getWallets } from "@wallet-standard/app";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { PasskeySync, VaultFailure } from "@/devnet/passkey-vault/failure";
import { Onboarding } from "@/onboarding/Onboarding";
import { forgetOwnerKey, OWNER_WALLET_NAME } from "@/onboarding/owner-key";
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

let storage: FakeIndexedDb;

beforeEach(() => {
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
      <Onboarding onClose={onClose} />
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
  const local = Object.keys(localStorage).map((key) => `${key}=${localStorage.getItem(key)}`);
  const kept = [...records.records].map(([name, value]) => `${name}=${describeValue(value)}`);

  return [...local, ...kept].join("\n");
}

function describeValue(value: unknown): string {
  if (value instanceof Uint8Array)
    return new TextDecoder().decode(value) + Array.from(value).join(",");
  if (typeof value === "object" && value !== null)
    return Object.values(value).map(describeValue).join("|");

  return String(value);
}

describe("the create flow", () => {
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

    for (const word of new Set(words)) {
      expect(storedText(storage)).not.toContain(word);
    }
    expect(
      getWallets()
        .get()
        .map((wallet) => wallet.name)
    ).toContain(OWNER_WALLET_NAME);
  });

  it("shows the typed not-available result of the last step", async () => {
    renderOnboarding();
    click("Create");
    fireEvent.click(screen.getByRole("checkbox", { name: "I saved these 24 words" }));
    click("Continue");
    click("Create passkey");
    await screen.findByText("Open your bunker");

    click("Open bunker");

    await screen.findByText("Post-quantum bunkers are not available yet");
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

  it("derives the key of the words, enrolls a passkey and drops the words", async () => {
    renderOnboarding();
    click("Restore");
    type(`  ${TEST_MNEMONIC.replaceAll(" ", "\n")}  `);

    click("Continue");
    expect(screen.queryByRole("textbox")).toBeNull();
    click("Create passkey");
    await screen.findByText("Your key is restored");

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
  });
});
