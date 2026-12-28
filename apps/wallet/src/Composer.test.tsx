// @vitest-environment jsdom

import type { IntentRequest } from "@intents/command/fill/prepare";
import { IMPLEMENTATION_DOCUMENTS, OFFERED } from "@intents/command/test/definitions";
import { resetService } from "@intents/command/test/service";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Acting } from "@/acting";
import { Composer } from "@/Composer";
import { useComposerState } from "@/composer-state";
import type { Planned } from "@/devnet/intent";
import { installDomStubs } from "@/test/dom";
import { testWallet } from "@/test/wallet";

const calls = vi.hoisted(() => ({ planIntents: vi.fn() }));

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
  signPlanned: vi.fn(),
  run: vi.fn(),
}));
vi.mock("@/devnet/queries", () => ({
  useDebounced: <T,>(value: T) => value,
  useHistory: () => ({ data: undefined }),
  useRentExemption: () => ({ data: undefined }),
}));

const SWAP = "swap 1 sol for usdc min out 5";
const BUNKER: Acting = { scope: { kind: "wallet" }, name: "Main" };
const OPS: Acting = { scope: { kind: "multisig", name: "Ops" }, name: "Ops" };

function plannedFor(intents: readonly IntentRequest[]): Planned {
  const display = intents.map((intent) => intent.interface);
  return {
    intents,
    preview: {
      chained: intents.map(() => []),
      measuredMints: [],
      heldBack: [],
      implementations: [],
    },
    text: { text: display.join("\n"), display, guarantees: intents.map(() => []), keptOutputs: [] },
    serviceChosen: { issuedAt: 0, expiresAt: Date.now() / 1000 + 300, relayLamports: null },
  } as unknown as Planned;
}

const wallet = testWallet({ offered: OFFERED });

/// A page beside the composer, as the app shows one.
function Shell(props: { page: string; acting: Acting }) {
  const state = useComposerState(true);

  return (
    <>
      <main>
        <h1>{props.page}</h1>
      </main>
      <Composer
        wide
        acting={props.acting}
        wallet={wallet}
        onLanded={() => undefined}
        state={state}
      />
    </>
  );
}

const client = new QueryClient();
const shown = (page: string, acting: Acting) => (
  <QueryClientProvider client={client}>
    <Shell page={page} acting={acting} />
  </QueryClientProvider>
);

const box = () => screen.getByRole("combobox", { name: "Command" }) as HTMLTextAreaElement;
const type = (text: string) => fireEvent.change(box(), { target: { value: text } });

beforeEach(() => {
  installDomStubs();
  resetService([
    { id: "test.swap", version: "1.0.0", implements: "chewing.glass/token.swap@^2" },
    ...IMPLEMENTATION_DOCUMENTS.filter(
      ({ id, implements: name }) => name.includes("token.transfer") && !id.includes("system.")
    ),
  ]);
  calls.planIntents.mockReset();
  calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => plannedFor(intents));
});
afterEach(cleanup);

it("keeps a typed command and its steps when the page changes", async () => {
  const view = render(shown("Main", BUNKER));
  type(SWAP);
  fireEvent.click(await screen.findByRole("button", { name: "Add a next step" }));
  type("send 1 sol to bob");

  view.rerender(shown("Contacts", BUNKER));

  expect(screen.getByRole("heading", { name: "Contacts" })).toBeTruthy();
  expect(screen.getByRole("list", { name: "Earlier steps" }).textContent).toContain(SWAP);
  expect(box().value).toBe("send 1 sol to bob");
  expect(screen.queryByText(/Now acting as/)).toBeNull();
});

it("acts as the multisig of the page, says so once, and plans the steps again for it", async () => {
  const view = render(shown("Main", BUNKER));
  expect(screen.getByRole("complementary", { name: "Act" }).textContent).toContain(
    "Acting as Main"
  );
  type(SWAP);
  fireEvent.click(await screen.findByRole("button", { name: "Add a next step" }));
  type("send 1 sol to bob");

  view.rerender(shown("Ops", OPS));

  expect(screen.getByRole("complementary", { name: "Act" }).textContent).toContain("Acting as Ops");
  expect(screen.getByRole("status").textContent).toBe(
    "Now acting as Ops. The command plans again for it."
  );
  // A multisig takes one command, so the steps wait in the box as the person typed them.
  expect(screen.queryByRole("list", { name: "Earlier steps" })).toBeNull();
  expect(box().value).toBe(`${SWAP} then send 1 sol to bob`);

  type("send 2 sol to bob");
  expect(screen.queryByText(/Now acting as/)).toBeNull();
});

it("says nothing when the account changes under an empty box", () => {
  const view = render(shown("Main", BUNKER));
  view.rerender(shown("Ops", OPS));

  expect(screen.queryByText(/Now acting as/)).toBeNull();
});
