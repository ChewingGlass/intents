// @vitest-environment jsdom

import type { VerifiedBuild } from "@intents/client/service-types";
import type { IntentRequest } from "@intents/command/fill/prepare";
import { OFFERED } from "@intents/command/test/definitions";
import { resetService } from "@intents/command/test/service";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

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

const SWAP = "swap 1 sol for usdc min out 5";

function plannedFor(intents: readonly IntentRequest[]): Planned {
  const display = intents.map((intent) => intent.interface);
  return {
    intents,
    preview: {
      alsoRuns: [],
      chained: intents.map(() => []),
      measuredMints: [],
      heldBack: [],
      implementations: [],
      builders: [],
    },
    text: {
      text: display.join("\n"),
      display,
      guarantees: intents.map(() => ["No other SOL or token leaves the vault."]),
      keptOutputs: [],
    },
    serviceChosen: { issuedAt: 0, expiresAt: Date.now() / 1000 + 300, relayLamports: null },
  } as unknown as Planned;
}

async function preview(): Promise<HTMLElement> {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <IntentPanel
        scope={{ kind: "wallet" }}
        wallet={testWallet({ offered: OFFERED })}
        onLanded={() => undefined}
      />
    </QueryClientProvider>
  );
  fireEvent.change(screen.getByRole("combobox", { name: "Command" }), {
    target: { value: SWAP },
  });

  return screen.findByRole("region", { name: "Preview" });
}

beforeEach(() => {
  installDomStubs();
  resetService([{ id: "test.swap", version: "1.0.0", implements: "solana.org/token.swap@^2" }]);
  calls.planIntents.mockReset();
  calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => plannedFor(intents));
});
afterEach(cleanup);

describe("the preview below md", () => {
  it("stacks what the vault gives and gets before the guarantees", async () => {
    const shown = await preview();
    const moves = within(shown).getByRole("list", { name: "What the vault gives and gets" });
    const enforced = within(shown).getByRole("region", { name: "Enforced onchain" });

    expect(moves.compareDocumentPosition(enforced) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const columns = moves.parentElement?.parentElement?.className ?? "";
    expect(columns).toContain("md:grid-cols-2");
    expect(columns).not.toMatch(/(^|\s)grid-cols-2/);
  });

  it("puts a Sign button at its foot that takes the width beside the countdown", async () => {
    const shown = await preview();
    const sign = within(shown).getByRole("button", { name: "Sign" });

    expect(sign.className).toContain("max-md:flex-1");
  });

  it("lists each fee and term as its own item", async () => {
    const shown = await preview();

    expect(within(shown).getByRole("list", { name: "Fees and terms" })).toBeTruthy();
  });
});

describe("what runs without the owner's signature", () => {
  it("shows the guard counter that the fee payer creates beside the text", async () => {
    const update =
      "Creates the guard counter of this wallet, which the fee payer pays once: 0.07 SOL of rent.";
    calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => {
      const planned = plannedFor(intents);
      planned.preview.alsoRuns = [update];

      return planned;
    });

    const notes = within(await preview()).getByRole("list", { name: "What this changes" });

    expect(notes.textContent).toBe(`Also runs without your signature: ${update}`);
  });
});

describe("the builder of a step", () => {
  const withBuilds = (verifiedBuild: VerifiedBuild) =>
    calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => {
      const planned = plannedFor(intents);
      planned.preview.builders = intents.map((intent) => ({
        implementation: intent.implementation ?? "",
        builder: { program: "Builder", deployment: null, verifiedBuild },
      }));

      return planned;
    });

  it("shows a Source verified badge that opens the source at the verified commit", async () => {
    withBuilds({
      status: "verified",
      repository: "https://github.com/acme/builder",
      commit: "8527ca1b",
      verifiedHash: "ab".repeat(32),
    });
    const facts = within(await preview()).getByRole("list", { name: "Fees and terms" });
    const badge = within(facts).getByRole("link", { name: "Source verified" });

    expect(badge.getAttribute("href")).toBe("https://github.com/acme/builder/tree/8527ca1b");
  });

  it("shows nothing for a builder without a verified build", async () => {
    withBuilds({ status: "unverified" });
    const shown = await preview();

    expect(within(shown).queryByText("Source verified")).toBeNull();
    expect(within(shown).queryByText(/verified build/)).toBeNull();
  });
});
