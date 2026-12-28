// @vitest-environment jsdom

import { OFFERED } from "@intents/command/test/definitions";
import { resetService } from "@intents/command/test/service";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { AppFrame } from "@/AppFrame";
import { BottomNav } from "@/BottomNav";
import { Composer } from "@/Composer";
import { useComposerState } from "@/composer-state";
import { useWide, WIDE_QUERY } from "@/media";
import { PhoneTopBar } from "@/Shell";
import { installDomStubs } from "@/test/dom";
import { testWallet } from "@/test/wallet";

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
vi.mock("@/devnet/intent", () => ({ planIntents: vi.fn(), signPlanned: vi.fn(), run: vi.fn() }));
vi.mock("@/devnet/queries", () => ({
  useDebounced: <T,>(value: T) => value,
  useHistory: () => ({ data: undefined }),
  useRentExemption: () => ({ data: undefined }),
}));

const wallet = testWallet({ offered: OFFERED });
const STARTED = { text: "send 1 sol to bob", caret: 17 };

/// The app's frame around one page whose row starts a command.
function Harness() {
  const wide = useWide();
  const state = useComposerState(wide);

  return (
    <AppFrame
      wide={wide}
      sheetOpen={state.sheetOpen}
      navigation={wide ? <nav aria-label="Main" /> : <PhoneTopBar />}
      bottomNav={
        <BottomNav
          route={{ page: "contacts" }}
          onAct={state.reveal}
          more={{ wallet, onCancelTexts: () => undefined, onDisconnect: () => undefined }}
        />
      }
      composer={
        <Composer
          wide={wide}
          acting={{ scope: { kind: "wallet" }, name: "Main" }}
          wallet={wallet}
          onLanded={() => undefined}
          state={state}
        />
      }
    >
      <button type="button" onClick={() => state.start(STARTED)}>
        Send to Bob
      </button>
    </AppFrame>
  );
}

function showAt(wide: boolean) {
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: query === WIDE_QUERY && wide,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }));
  render(
    <QueryClientProvider client={new QueryClient()}>
      <Harness />
    </QueryClientProvider>
  );
}

const box = () => screen.getByRole("combobox", { name: "Command" }) as HTMLTextAreaElement;

beforeEach(() => {
  installDomStubs();
  resetService([]);
});
afterEach(cleanup);

describe("below lg", () => {
  it("shows the bottom bar, and Act opens the sheet with the focus in the box", () => {
    showAt(false);
    const bar = screen.getByRole("navigation", { name: "Main" });
    for (const name of ["Home", "Contacts", "Scope"])
      expect(within(bar).getByRole("link", { name })).toBeTruthy();
    expect(within(bar).getByRole("link", { name: "Contacts" }).getAttribute("aria-current")).toBe(
      "page"
    );
    expect(screen.queryByRole("dialog")).toBeNull();

    const act = within(bar).getByRole("button", { name: "Act" });
    act.focus();
    fireEvent.click(act);

    expect(screen.getByRole("dialog", { name: "Act" })).toBeTruthy();
    expect(document.activeElement).toBe(box());
    expect(screen.getByRole("main").hasAttribute("inert")).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(act);
  });

  it("opens the sheet with the command that a row starts, and keeps it when closed", () => {
    showAt(false);
    fireEvent.click(screen.getByRole("button", { name: "Send to Bob" }));

    expect(screen.getByRole("dialog", { name: "Act" })).toBeTruthy();
    expect(box().value).toBe(STARTED.text);

    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    fireEvent.click(screen.getByRole("button", { name: "Act" }));
    expect(box().value).toBe(STARTED.text);
  });

  it("closes the sheet on Esc once the box has nothing to clear", () => {
    showAt(false);
    fireEvent.click(screen.getByRole("button", { name: "Act" }));
    fireEvent.keyDown(screen.getByRole("button", { name: "Close" }), { key: "Escape" });

    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("from lg", () => {
  it("shows the composer beside the page and no bottom bar", () => {
    showAt(true);

    expect(screen.queryByRole("button", { name: "Act" })).toBeNull();
    expect(screen.getByRole("complementary", { name: "Act" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Send to Bob" }));
    expect(box().value).toBe(STARTED.text);
  });
});
