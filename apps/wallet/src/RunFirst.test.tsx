// @vitest-environment jsdom

import type { IntentRequest } from "@intents/command/fill/prepare";
import { OFFERED } from "@intents/command/test/definitions";
import { resetService } from "@intents/command/test/service";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { DevnetError } from "@/devnet/errors";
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
    wallet: { address: "Vector", vault: "Vault", scope: { address: "Scope" } },
  }),
}));
vi.mock("@/devnet/label-delay", async (original) => ({
  ...(await original<typeof import("@/devnet/label-delay")>()),
  useLabelDelay: () => undefined,
}));
vi.mock("@/devnet/intent", () => ({
  planIntents: (...input: unknown[]) => calls.planIntents(...input),
  signPlanned: async () => "signature",
  run: async () => ({ signatures: ["landed"], textSignature: "", answer: {} }),
}));
vi.mock("@/devnet/queries", () => ({
  useDebounced: <T,>(value: T) => value,
  useHistory: () => ({ data: undefined }),
  useRentExemption: () => ({ data: undefined }),
}));

// biome-ignore lint/security/noSecrets: a public stake pool address.
const JITO = "Jito4APyf642JPZPx3hGc6WWJ8zPKtRbRs4P815Awbb";
const STAKE = "liquid stake 0.001 sol in jito min out 0.0009";
const UPDATE = "solana.org/stake.liquid.update";

/// The service refuses the stake until the pool's update runs, and plans the update.
function answer(intents: readonly IntentRequest[]): Planned {
  const [intent] = intents;
  if (!intent?.interface.startsWith(UPDATE))
    throw new DevnetError({
      kind: "service",
      code: "runFirst",
      message: "This stake pool needs its update for this epoch first. Run …",
      findings: [],
      logs: [],
      refusal: {
        code: "poolUpdateDue",
        message: "This stake pool needs its update for this epoch first.",
      },
      runFirst: { interface: `${UPDATE}@^1`, inputs: { pool: JITO }, times: 1 },
    });

  const display = intents.map((one) => one.interface);
  return {
    intents,
    preview: {
      alsoRuns: [],
      chained: [[]],
      measuredMints: [],
      heldBack: [],
      implementations: [],
      builders: [],
    },
    text: { text: display.join("\n"), display, guarantees: [[]], keptOutputs: [] },
    serviceChosen: { issuedAt: 0, expiresAt: Date.now() / 1000 + 300, relayLamports: null },
  } as unknown as Planned;
}

const box = () => screen.getByRole("combobox", { name: "Command" }) as HTMLTextAreaElement;

beforeEach(() => {
  installDomStubs();
  resetService([
    {
      id: "solana.org/splStakePool.liquid",
      version: "2.1.0",
      implements: "solana.org/stake.liquid@^2",
    },
    { id: "solana.org/splStakePool.liquid.update", version: "1.0.0", implements: `${UPDATE}@^1` },
  ]);
  calls.planIntents.mockReset();
  calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => answer(intents));

  render(
    <QueryClientProvider client={new QueryClient()}>
      <IntentPanel
        scope={{ kind: "wallet" }}
        wallet={testWallet({ offered: OFFERED })}
        onLanded={() => undefined}
      />
    </QueryClientProvider>
  );
});
afterEach(cleanup);

it("names the update that runs first, writes it in the bar, then offers the stake again", async () => {
  fireEvent.change(box(), { target: { value: STAKE } });

  const prompt = await screen.findByRole("status", { name: "Run first" });
  expect(prompt.textContent).toContain("Run:");
  expect(screen.getByText("This stake pool needs its update for this epoch first.")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "update stake pool jito" }));
  expect(box().value.trim()).toBe("update stake pool jito");

  await screen.findByText("Press Enter to sign");
  fireEvent.keyDown(box(), { key: "Enter" });
  const resume = await screen.findByRole("button", { name: STAKE });

  fireEvent.click(resume);
  await waitFor(() => expect(box().value.trim()).toBe(STAKE));
});
