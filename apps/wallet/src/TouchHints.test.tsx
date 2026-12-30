// @vitest-environment jsdom

import type { IntentRequest } from "@intents/command/fill/prepare";
import { OFFERED } from "@intents/command/test/definitions";
import { resetService } from "@intents/command/test/service";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Planned } from "@/devnet/intent";
import { IntentPanel } from "@/Intent";
import { COARSE_POINTER_QUERY, PHONE_QUERY } from "@/media";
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
      chained: intents.map(() => []),
      alsoRuns: [],
      measuredMints: [],
      heldBack: [],
      implementations: [],
      builders: [],
    },
    text: { text: display.join("\n"), display, guarantees: intents.map(() => []), keptOutputs: [] },
    serviceChosen: { issuedAt: 0, expiresAt: Date.now() / 1000 + 300, relayLamports: null },
  } as unknown as Planned;
}

function shown(coarse: boolean, phone = false) {
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: (query === COARSE_POINTER_QUERY && coarse) || (query === PHONE_QUERY && phone),
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }));
  render(
    <QueryClientProvider client={new QueryClient()}>
      <IntentPanel
        scope={{ kind: "wallet" }}
        wallet={testWallet({ offered: OFFERED })}
        onLanded={() => undefined}
      />
    </QueryClientProvider>
  );
}

const type = (text: string) =>
  fireEvent.change(screen.getByRole("combobox", { name: "Command" }), { target: { value: text } });

beforeEach(() => {
  installDomStubs();
  resetService([{ id: "test.swap", version: "1.0.0", implements: "solana.org/token.swap@^2" }]);
  calls.planIntents.mockReset();
  calls.planIntents.mockImplementation(async (intents: IntentRequest[]) => plannedFor(intents));
});
afterEach(cleanup);

describe("on a touch screen", () => {
  it("names no key, and shows a control for each key's action", async () => {
    shown(true);
    type("swap 1 sol");
    expect(screen.queryByText("Tab completes")).toBeNull();

    type(SWAP);
    await screen.findByRole("region", { name: "Preview" });

    expect(screen.getByRole("status").textContent).toBe("Ready to sign");
    expect(document.body.textContent).not.toMatch(/Press Enter|Enter signs|Ctrl K|⌘K/);
    expect(document.querySelectorAll("kbd")).toHaveLength(0);
    expect(screen.getByRole("button", { name: "Clear the command" })).toBeTruthy();
    expect(screen.getAllByRole("button", { name: "Sign" })).toHaveLength(2);
  });

  it("clears the command with the clear button", async () => {
    shown(true);
    type(SWAP);
    fireEvent.click(screen.getByRole("button", { name: "Clear the command" }));

    expect((screen.getByRole("combobox", { name: "Command" }) as HTMLTextAreaElement).value).toBe(
      ""
    );
  });
});

describe("a whole command on a touch screen", () => {
  const area = () => screen.getByRole("combobox", { name: "Command" });

  it("keeps the list closed under its preview until the person taps the box", async () => {
    shown(true);
    type(SWAP);
    await screen.findByRole("region", { name: "Preview" });
    expect(screen.queryByRole("listbox")).toBeNull();

    fireEvent.click(area());
    expect(screen.getByRole("listbox")).toBeTruthy();
  });

  const pickVia = (coarse: boolean) => {
    shown(coarse);
    type(`${SWAP} via `);
    const [first] = screen.getAllByRole("option");
    if (first === undefined) throw new Error("The list offers no route");
    fireEvent.click(first);
    expect((area() as HTMLTextAreaElement).value).toMatch(/ via \S+ $/);
  };

  it("closes the list when a picked row completes it", () => {
    pickVia(true);
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  it("keeps the options after a picked row with a mouse", () => {
    pickVia(false);
    expect(screen.getByRole("listbox")).toBeTruthy();
  });

  it("opens the list for a space that the person types", async () => {
    shown(true);
    type(SWAP);
    await screen.findByRole("region", { name: "Preview" });

    type(`${SWAP} `);
    expect(screen.getByRole("listbox")).toBeTruthy();
  });
});

describe("with a mouse", () => {
  it("names the keys, at any width", async () => {
    shown(false);
    type(SWAP);
    await screen.findByRole("region", { name: "Preview" });

    expect(screen.getByRole("status").textContent).toBe("Press Enter to sign");
    expect(document.querySelectorAll("kbd").length).toBeGreaterThan(0);
  });
});

describe("an opened preview", () => {
  const scrolled = vi.fn();
  beforeEach(() => {
    scrolled.mockClear();
    Element.prototype.scrollIntoView = scrolled;
  });

  it("comes into view on a phone, with the bar at the top", async () => {
    shown(true, true);
    type(SWAP);
    const preview = await screen.findByRole("region", { name: "Preview" });

    expect(scrolled).toHaveBeenCalledTimes(1);
    expect(scrolled.mock.contexts[0]).toBe(screen.getByRole("region", { name: "Command" }));
    expect(scrolled).toHaveBeenCalledWith({ block: "start", behavior: "smooth" });
    expect(preview).toBeTruthy();
  });

  it("stays where it is on a wide screen", async () => {
    shown(false);
    type(SWAP);
    await screen.findByRole("region", { name: "Preview" });

    expect(scrolled).not.toHaveBeenCalled();
  });
});
