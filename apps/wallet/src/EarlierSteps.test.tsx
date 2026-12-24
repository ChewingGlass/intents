// @vitest-environment jsdom

import type { IntentRequest } from "@intents/command/fill/prepare";
import { IMPLEMENTATION_DOCUMENTS, OFFERED } from "@intents/command/test/definitions";
import { resetService } from "@intents/command/test/service";
import { BOB, USDC_MINT } from "@intents/command/test/wallet";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Planned } from "@/devnet/intent";
import { IntentPanel } from "@/Intent";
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

const FROM_SWAP = { intent: 0, output: "received" };
const SWAP = "swap 1 sol for usdc min out 5";

/// The answer of the service: each intent after the first reads the swap, at an estimate of 19.97.
function plannedFor(intents: readonly IntentRequest[]): Planned {
  const display = intents.map((intent) => intent.interface);
  const chained = intents.map((_, position) =>
    position === 0
      ? []
      : [
          {
            input: "amount",
            from: FROM_SWAP,
            estimate: { amount: "19970000", mint: USDC_MINT },
          },
        ]
  );

  return {
    intents,
    preview: { chained, landedMints: [], heldBack: [], implementations: [] },
    text: { text: display.join("\n"), display, guarantees: [[]], keptOutputs: [] },
    serviceChosen: { issuedAt: 0, expiresAt: Date.now() / 1000 + 300, relayLamports: null },
  } as unknown as Planned;
}

const box = () => screen.getByRole("combobox", { name: "Command" }) as HTMLTextAreaElement;
const type = (text: string) => fireEvent.change(box(), { target: { value: text } });
const plannedLast = (): readonly IntentRequest[] => calls.planIntents.mock.lastCall?.[0];

beforeEach(() => {
  installDomStubs();
  resetService([
    { id: "test.swap", version: "1.0.0", implements: "chewing.glass/token.swap@^2" },
    ...IMPLEMENTATION_DOCUMENTS.filter(({ implements: name }) => name.includes("token.transfer")),
  ]);
  calls.planIntents.mockReset();
  calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => plannedFor(intents));
  const [sol] = testWallet().holdings;
  const wallet = testWallet({ offered: OFFERED, holdings: sol === undefined ? [] : [sol] });

  render(
    <QueryClientProvider client={new QueryClient()}>
      <IntentPanel scope={{ kind: "wallet" }} wallet={wallet} onLanded={() => undefined} />
    </QueryClientProvider>
  );
});
afterEach(cleanup);

it("plans a send of what the swap adds in one text with the swap", async () => {
  type(SWAP);
  fireEvent.click(await screen.findByRole("button", { name: "Add a next step" }));

  expect(screen.getByRole("list", { name: "Earlier steps" }).textContent).toContain(SWAP);
  expect(box().value).toBe("");

  type("send received usdc to bob");
  const amounts = await screen.findByRole("list", { name: "Amounts from earlier steps" });

  expect(plannedLast()).toHaveLength(2);
  expect(plannedLast()[1]).toMatchObject({ inputs: { to: BOB, amount: { from: FROM_SWAP } } });
  expect(amounts.textContent).toMatch(/All .* that step 1 adds/);
  expect(amounts.textContent).toMatch(/Estimate, not in the text that you sign: about 19.97/);
});

it("takes the last step back into the box", async () => {
  type(SWAP);
  fireEvent.click(await screen.findByRole("button", { name: "Add a next step" }));
  fireEvent.click(screen.getByRole("button", { name: "Edit step 1" }));

  expect(box().value).toBe(SWAP);
  expect(screen.queryByRole("list", { name: "Earlier steps" })).toBeNull();
});
