// @vitest-environment jsdom
// A scope action typed in the main command bar: the bar fills the bunker's own scope, the plan
// runs the same lockout check as on the scope page, and signing a one-way change opens the dialog
// that asks the owner to confirm it.

import type { IntentRequest } from "@intents/command/fill/prepare";
import { IMPLEMENTATION_DOCUMENTS, OFFERED } from "@intents/command/test/definitions";
import { resetService } from "@intents/command/test/service";
import { VAULT } from "@intents/command/test/wallet";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Planned } from "@/devnet/intent";
import { shownOneWay } from "@/devnet/one-way-confirmation";
import { checkScopeText } from "@/devnet/scope-lockout";
import type { Session } from "@/devnet/session";
import { IntentPanel } from "@/Intent";
import { registryValues } from "@/model/registry-values";
import { OneWayConfirmation } from "@/OneWayWarning";
import { CATALOG, TRANSFER, TRANSFER_ALL } from "@/test/catalog";
import { installDomStubs } from "@/test/dom";
import { OWN_SCOPE } from "@/test/scope-view";
import { testWallet } from "@/test/wallet";

const planned = vi.hoisted((): IntentRequest[][] => []);

const SESSION = vi.hoisted(() => ({
  owner: { address: "Owner" },
  wallet: {
    address: "Vector",
    vault: "",
    index: 0,
    scope: { kind: "own", address: "Scope" },
  },
  wallets: [],
}));

vi.mock("@/devnet/verifier", () => ({}));
vi.mock("@/devnet/command-service", async () => ({
  commandService: (await import("@intents/command/test/service")).testCommandService,
}));
vi.mock("@/devnet/session-context", () => ({ useSession: () => SESSION }));
vi.mock("@/devnet/intent", async (original) => {
  const actual = await original<typeof import("@/devnet/intent")>();
  const { checkScopeText: check } = await import("@/devnet/scope-lockout");

  return {
    ...actual,
    planIntents: async (intents: IntentRequest[], session: Session) => {
      planned.push(intents);
      const { oneWay, notes } = await check(intents, session);

      return {
        ...plannedFor(intents),
        ...(oneWay === null ? {} : { oneWay }),
        ...(notes === null ? {} : { scope: notes }),
      };
    },
    run: vi.fn(),
  };
});
vi.mock("@/devnet/queries", () => ({
  useDebounced: <T,>(value: T) => value,
  useHistory: () => ({ data: undefined }),
  useRentExemption: () => ({ data: undefined }),
}));
vi.mock("@/devnet/scope", async (original) => ({
  ...(await original<typeof import("@/devnet/scope")>()),
  readScope: async () => ({ ...(await import("@/test/scope-view")).OWN_SCOPE }),
}));
vi.mock("@/devnet/held-scope", () => ({
  readHeldScope: async (scope: { rules: { rule: string }[] }) => ({
    allows: scope.rules.map(({ rule }) => ({ rule, limits: [] })),
    restrictions: [],
  }),
}));
vi.mock("@/devnet/registry-labels", () => ({
  readBook: async () => [
    {
      address: (await import("@intents/command/test/wallet")).VAULT,
      name: "Savings",
      kind: "wallet",
    },
  ],
}));
vi.mock("@/devnet/catalog", () => ({ readCatalog: async () => CATALOG }));
vi.mock("@/devnet/rpc", async (original) => ({
  ...(await original<typeof import("@/devnet/rpc")>()),
  rentExemption: async (bytes: number) => (bytes === 0 ? 0n : 3_000_000n),
}));

function plannedFor(intents: readonly IntentRequest[]): Planned {
  const display = intents.map((intent) => intent.interface);
  return {
    intents,
    preview: {
      chained: intents.map(() => []),
      alsoRuns: [],
      measuredMints: [],
      heldBack: [],
      implementations: [],
      builders: [],
    },
    text: { text: display.join("\n"), display, guarantees: [[]], keptOutputs: [] },
    serviceChosen: { issuedAt: 0, expiresAt: Date.now() / 1000 + 300, relayLamports: null },
  } as unknown as Planned;
}

async function typed(text: string): Promise<HTMLElement> {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <IntentPanel
        scope={{ kind: "wallet" }}
        wallet={testWallet({
          offered: { ...OFFERED, named: registryValues(CATALOG) },
          ownScope: OWN_SCOPE.address,
        })}
        onLanded={() => undefined}
      />
      <OneWayConfirmation />
    </QueryClientProvider>
  );
  fireEvent.change(screen.getByRole("combobox", { name: "Command" }), { target: { value: text } });

  return screen.findByRole("region", { name: "Preview" });
}

beforeEach(() => {
  SESSION.wallet.vault = VAULT;
  installDomStubs();
  resetService(IMPLEMENTATION_DOCUMENTS);
});

afterEach(() => {
  act(() => shownOneWay()?.settle(false));
  cleanup();
});

describe("a scope action in the main bar", () => {
  it("fills the bunker's own scope and says what the change leaves", async () => {
    const preview = within(await typed("allow everything from ore.com"));

    expect(preview.getByText("Can still send: yes, to anyone.")).toBeTruthy();
    expect(preview.getByText("It applies as soon as you sign.")).toBeTruthy();
    expect(
      preview.getByText("It holds 0.003 SOL of rent, which you get back when you remove the rules.")
    ).toBeTruthy();
  });

  it("opens the one-way dialog when the owner signs a freeze", async () => {
    const preview = within(await typed("freeze this bunker"));

    expect(preview.getByText("This cannot be undone")).toBeTruthy();
    fireEvent.click(preview.getByRole("button", { name: "Sign" }));

    expect(await screen.findByLabelText("Type Savings to confirm")).toBeTruthy();
  });

  it("refuses a change after which the bunker could never move its funds", async () => {
    const intents: IntentRequest[] = [
      {
        interface: "solana.org/scope.story.onlyPublisher@1.0.0",
        implementation: "solana.org/intents.scope.story.onlyPublisher@1.0.0",
        inputs: { scope: OWN_SCOPE.address, organizations: ["chewing.glass"] },
      },
    ];

    await expect(checkScopeText(intents, SESSION as unknown as Session)).rejects.toMatchObject({
      failure: { reason: expect.stringContaining("The funds would stay in the vault for ever.") },
    });
  });

  it("restricts every send to labeled addresses in one change, each with its recipient", async () => {
    const preview = within(await typed("only allow sends to labeled addresses"));

    expect(preview.getByText("Can still send: only to its labeled addresses.")).toBeTruthy();
    expect(planned.at(-1)?.[0]?.inputs.actions).toEqual([
      `${TRANSFER}@^1 to`,
      `${TRANSFER_ALL}@^1 to`,
    ]);
  });

  it("limits the sends that state an amount, and names the sends that stay unlimited", async () => {
    const preview = within(await typed("limit sends to 1 sol"));

    expect(planned.at(-1)?.[0]?.inputs.actions).toEqual([`${TRANSFER}@^1 amount mint`]);
    expect(preview.getByText(/^These sends have no limit: Send all … to …\./)).toBeTruthy();
  });

  it("refuses an action that does not name the input that the restriction limits", async () => {
    const intents: IntentRequest[] = [
      {
        interface: "solana.org/scope.story.sendToLabeled@1.0.0",
        implementation: "solana.org/intents.scope.story.sendToLabeled@1.0.0",
        inputs: { scope: OWN_SCOPE.address, actions: [`${TRANSFER}@^1`] },
      },
    ];

    await expect(checkScopeText(intents, SESSION as unknown as Session)).rejects.toMatchObject({
      failure: { reason: expect.stringContaining(`${TRANSFER}@^1 does not name the input`) },
    });
  });
});
