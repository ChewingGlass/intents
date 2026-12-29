// @vitest-environment jsdom

import { parse } from "@intents/command/parse";
import { BOB, VAULT } from "@intents/command/test/wallet";
import { wordsOf } from "@intents/command/words";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { CopyContacts } from "@/CopyContacts";
import type { VectorWallet } from "@/devnet/vector";
import { testRowCommands, testWallet } from "@/test/wallet";

// biome-ignore lint/security/noSecrets: a public devnet address.
const ALICE = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
// biome-ignore lint/security/noSecrets: a public devnet address.
const OPS = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const OTHER_VAULT = "Other111111111111111111111111111111111111111";

const bunker = (vault: string, index: number): VectorWallet => ({
  address: `account-${index}`,
  vault,
  scope: { kind: "own", address: "Scope" },
  index,
  origin: "derived",
});
const OTHER_BOOK = [
  { name: "Savings", address: OTHER_VAULT, kind: "wallet" },
  { name: "bob", address: BOB, kind: "person" },
  { name: "alice", address: ALICE, kind: "wallet" },
  { name: "Ops", address: OPS, kind: "multisig" },
];

vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({ wallets: [bunker(VAULT, 0), bunker(OTHER_VAULT, 1)] }),
}));
vi.mock("@/devnet/queries", () => ({
  useBooks: (vaults: string[]) => vaults.map((vault) => (vault === OTHER_VAULT ? OTHER_BOOK : [])),
}));

afterEach(cleanup);

it("plans one naming command with only the entries that the bunker lacks", () => {
  const onStart = vi.fn();
  const commands = testRowCommands(onStart);
  render(<CopyContacts wallet={testWallet()} commands={commands} />);

  fireEvent.click(screen.getByRole("button", { name: "Copy contacts from Savings" }));

  expect(onStart).toHaveBeenCalledTimes(1);
  const values = parse(wordsOf(onStart.mock.calls[0]?.[0].text ?? ""), commands.context).values;
  expect(values).toEqual({
    addresses: `${OTHER_VAULT},${ALICE},${OPS}`,
    labels: "Savings,alice,Ops",
    kinds: "wallet,wallet,multisig",
  });
});
