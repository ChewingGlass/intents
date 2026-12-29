// @vitest-environment jsdom

import type { IntentRequest } from "@intents/command/fill/prepare";
import { short } from "@intents/command/model/addresses";
import { IMPLEMENTATION_DOCUMENTS, OFFERED, testContext } from "@intents/command/test/definitions";
import { resetService } from "@intents/command/test/service";
import { BOB, USDC_MINT, VAULT } from "@intents/command/test/wallet";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Contact, Landed, WalletState } from "@/data";
import type { Planned } from "@/devnet/intent";
import type { LandedCommand, Preview } from "@/Flow";
import { IntentPanel } from "@/Intent";
import { LandedNames, UnnamedLine } from "@/NameAddresses";
import { installDomStubs } from "@/test/dom";
import { testWallet } from "@/test/wallet";

const calls = vi.hoisted(() => ({ planIntents: vi.fn(), plan: vi.fn() }));

vi.mock("@/devnet/verifier", () => ({}));
vi.mock("@/devnet/command-service", async () => ({
  commandService: (await import("@intents/command/test/service")).testCommandService,
}));
vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({
    owner: { address: "Owner" },
    wallet: { address: "Vector", vault: "Vault" },
  }),
}));
vi.mock("@/devnet/intent", () => ({
  planIntents: (...input: unknown[]) => calls.planIntents(...input),
  plan: (...input: unknown[]) => calls.plan(...input),
  signPlanned: async () => "signature",
  run: async () => ({ signatures: ["landed"] }),
}));
vi.mock("@/devnet/queries", () => ({
  useDebounced: <T,>(value: T) => value,
  useHistory: () => ({ data: undefined }),
  useRentExemption: () => ({ data: undefined }),
}));

// biome-ignore lint/security/noSecrets: a public address.
const STRANGER = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
// biome-ignore lint/security/noSecrets: a public address that no list names.
const NEW_MINT = "Gx8nQ4bU2eTj4ZsLnTGLcZ5kAhKLpxv6Ufy6HS4ZQpJq";
const SEND = `send 1 usdc to ${STRANGER}`;

/// The service prints each address of the inputs in full, unless the book labels it.
function plannedFor(intents: readonly IntentRequest[], book: readonly Contact[]): Planned {
  const named = (value: unknown) =>
    typeof value !== "string" ? "" : (book.find((entry) => entry.address === value)?.name ?? value);
  const lines = intents.map(({ inputs }) => `send ${named(inputs.mint)} to ${named(inputs.to)}`);

  return {
    intents,
    preview: { chained: [], measuredMints: [], heldBack: [], implementations: [], builders: [] },
    text: {
      text: lines.join("\n"),
      display: lines,
      guarantees: lines.map(() => []),
      keptOutputs: [],
    },
    serviceChosen: { issuedAt: 0, expiresAt: Date.now() / 1000 + 300, relayLamports: null },
  } as unknown as Planned;
}

const box = () => screen.getByRole("combobox", { name: "Command" }) as HTMLTextAreaElement;
const type = (text: string) => fireEvent.change(box(), { target: { value: text } });
const client = () => new QueryClient();

let wallet: WalletState;
let rerender: (node: ReactNode) => void;
const landings: Landed[] = [];

function panel(next: WalletState) {
  return (
    <QueryClientProvider client={queryClient}>
      <IntentPanel scope={{ kind: "wallet" }} wallet={next} onLanded={onLanded} />
    </QueryClientProvider>
  );
}

/// A landed label adds its addresses to the book, as the page's refresh reads it.
function onLanded(landed: Landed) {
  landings.push(landed);
  const [intent] = calls.plan.mock.lastCall ?? [];
  const {
    addresses = [],
    labels = [],
    kinds = [],
  } = (intent as IntentRequest).inputs as Record<string, string[]>;
  const added = addresses.map((address, at) => ({
    address,
    name: labels[at] ?? "",
    kind: kinds[at] ?? "",
  }));
  wallet = { ...wallet, book: [...wallet.book, ...added] };
  rerender(panel(wallet));
}

let queryClient: QueryClient;

beforeEach(() => {
  installDomStubs();
  resetService(
    IMPLEMENTATION_DOCUMENTS.filter(
      ({ id, implements: name }) =>
        (name.includes("token.transfer") && !id.includes("system.")) ||
        name.startsWith("solana.org/labels.add@")
    )
  );
  calls.planIntents.mockReset();
  calls.planIntents.mockImplementation(async (intents: IntentRequest[]) =>
    plannedFor(intents, wallet.book)
  );
  calls.plan.mockReset();
  calls.plan.mockImplementation(async (intent: IntentRequest) => plannedFor([intent], []));
  landings.length = 0;
  queryClient = client();
  wallet = testWallet({ offered: OFFERED });
  rerender = render(panel(wallet)).rerender;
});
afterEach(cleanup);

const nameField = (address: string) =>
  screen.getByRole("textbox", { name: `Name for ${short(address)}` }) as HTMLInputElement;

it("offers to name the addresses that the text prints in full, and opens the list", async () => {
  type(SEND);

  expect(await screen.findByText(/^2 addresses have no name\./)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Name them" }));

  expect(nameField(STRANGER).value).toBe("");
  expect(nameField(USDC_MINT).value).toBe("USDC");
});

it("signs one label text for every name, then plans the command again with the names", async () => {
  type(`send 0.1 sol to bob then ${SEND}`);
  fireEvent.click(await screen.findByRole("button", { name: "Name them" }));
  fireEvent.change(nameField(STRANGER), { target: { value: "Eve" } });
  const plansBefore = calls.planIntents.mock.calls.length;
  fireEvent.click(screen.getByRole("button", { name: "Save names" }));

  await waitFor(() => expect(landings).toHaveLength(1));
  expect(calls.plan).toHaveBeenCalledTimes(1);
  expect(calls.plan.mock.lastCall?.[0]).toMatchObject({
    interface: expect.stringContaining("solana.org/labels.add"),
    inputs: {
      addresses: [STRANGER, USDC_MINT],
      labels: ["Eve", "USDC"],
      kinds: ["wallet", "mint"],
    },
  });

  await waitFor(() => expect(screen.queryByText(/have no name/)).toBeNull());
  expect(box().value).toBe(SEND);
  expect(screen.getByRole("list", { name: "Earlier steps" }).textContent).toContain("bob");
  expect(calls.planIntents.mock.calls.length).toBeGreaterThan(plansBefore);
  const replanned: IntentRequest[] = calls.planIntents.mock.lastCall?.[0];
  expect(replanned).toHaveLength(2);
  expect(replanned[1]?.inputs.to).toBe(STRANGER);
  expect(screen.getByRole("region", { name: "Preview" }).textContent).toContain("Eve");
});

it("leaves a skipped address out of the label text", async () => {
  type(SEND);
  fireEvent.click(await screen.findByRole("button", { name: "Name them" }));
  const [, skipUsdc] = screen.getAllByRole("button", { name: "Skip" });
  if (skipUsdc !== undefined) fireEvent.click(skipUsdc);
  fireEvent.change(nameField(STRANGER), { target: { value: "Eve" } });
  fireEvent.click(screen.getByRole("button", { name: "Save name" }));

  await waitFor(() => expect(landings).toHaveLength(1));
  expect(calls.plan.mock.lastCall?.[0]).toMatchObject({
    inputs: { addresses: [STRANGER], labels: ["Eve"], kinds: ["wallet"] },
  });
});

it("says why a name is refused, and signs nothing", async () => {
  type(SEND);
  fireEvent.click(await screen.findByRole("button", { name: "Name them" }));
  fireEvent.change(nameField(STRANGER), { target: { value: "Bob" } });
  fireEvent.click(screen.getByRole("button", { name: "Save names" }));

  expect(screen.getByRole("alert").textContent).toBe("You already have a contact with this name.");
  expect(calls.plan).not.toHaveBeenCalled();
});

const ready = (intents: IntentRequest[]): Preview => ({
  kind: "ready",
  planned: plannedFor(intents, []),
  newKeys: [],
  steps: [],
  decimals: new Map(),
  added: [],
  matched: {} as Extract<Preview, { kind: "ready" }>["matched"],
  bookAtPlan: "",
});

const sendIntent: IntentRequest = {
  interface: "solana.org/token.transfer@^1",
  implementation: "solana.org/splToken.transfer@1.0.5",
  inputs: { from: VAULT, to: STRANGER, mint: USDC_MINT, amount: { decimal: "1" } },
};

it("shows nothing on a multisig page, which cannot sign a label", () => {
  const line = (scope: Parameters<typeof testContext>[1]) => {
    const context = { ...testContext({}, scope), wallet: testWallet({ offered: OFFERED }) };
    return (
      <UnnamedLine
        preview={ready([sendIntent])}
        phase="draft"
        holdings={[]}
        context={context}
        onLanded={() => undefined}
      />
    );
  };

  const { container } = render(line({ kind: "multisig", name: "team" }));
  expect(container.textContent).toBe("");
  cleanup();
  render(line({ kind: "wallet" }));
  expect(screen.getByText(/^2 addresses have no name\./)).toBeTruthy();
});

it("offers on the landed card a name for a token that the landing added", () => {
  const added = { mint: NEW_MINT, symbol: NEW_MINT, name: NEW_MINT, decimals: 6 };
  const holdings = [...testWallet().holdings, { ...added, amount: 1, units: "1000000" }];
  const named = { ...testWallet({ offered: OFFERED, holdings }), book: [...testWallet().book] };
  const signed = ready([{ ...sendIntent, inputs: { ...sendIntent.inputs, to: BOB } }]);
  const landed = {
    before: testWallet().holdings,
    signed: signed.kind === "ready" ? signed : null,
  } as unknown as LandedCommand;
  const context = { ...testContext(), wallet: named, offered: OFFERED };

  render(
    <QueryClientProvider client={client()}>
      <LandedNames landed={landed} context={context} onLanded={() => undefined} />
    </QueryClientProvider>
  );

  expect(screen.getByRole("button", { name: "Name USDC" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: `Name ${short(NEW_MINT)}` }));
  expect(nameField(NEW_MINT).value).toBe("");
  expect(screen.queryByRole("textbox", { name: `Name for ${short(USDC_MINT)}` })).toBeNull();
});
