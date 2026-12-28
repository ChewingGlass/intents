// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ScopePrompt } from "@/onboarding/ScopePrompt";
import { installDomStubs } from "@/test/dom";

vi.mock("@/devnet/catalog", async () => {
  const { CATALOG } = await import("@/test/catalog");
  return { useCatalog: () => ({ data: CATALOG, isPending: false, isError: false }) };
});

afterEach(cleanup);

function renderPrompt() {
  installDomStubs();
  const onChoose = vi.fn();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ScopePrompt onChoose={onChoose} />
    </QueryClientProvider>
  );

  return onChoose;
}

const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const pick = (name: string) => fireEvent.click(screen.getByRole("radio", { name }));
const openAdvanced = () => act(() => fireEvent.click(screen.getByText("Advanced")));

describe("the scope prompt of a connected wallet", () => {
  it("says what the bunker can do from the start, and opens it with one click", () => {
    const onChoose = renderPrompt();
    expect(screen.getByText(/From the start, your bunker can use chewing.glass/)).toBeTruthy();

    click("Open bunker");

    expect(onChoose).toHaveBeenCalledExactlyOnceWith({ kind: "default" });
  });

  it("opens with a publisher that the defaults lack, as one list of entries", () => {
    const onChoose = renderPrompt();
    expect(screen.getByText(/not available in US/)).toBeTruthy();

    fireEvent.click(screen.getByRole("checkbox", { name: "Also allow ore.com" }));
    click("Open bunker");

    expect(onChoose).toHaveBeenCalledWith({
      kind: "custom",
      entries: ["org:solana.org", "org:chewing.glass", "org:ore.com"],
    });
  });

  it("writes custom rules and refuses a list that strands the bunker", async () => {
    const onChoose = renderPrompt();
    await openAdvanced();
    pick("Write the rules");
    expect(screen.getByText("org:solana.org")).toBeTruthy();

    click("Remove org:chewing.glass");
    expect(screen.getByRole("alert").textContent).toContain("scope.widen");
    expect(
      (screen.getByRole("button", { name: "Open bunker" }) as HTMLButtonElement).disabled
    ).toBe(true);

    fireEvent.change(screen.getByLabelText("Rule to add"), { target: { value: "org:ore.com" } });
    click("Add");
    fireEvent.change(screen.getByLabelText("Rule to add"), {
      target: { value: "org:chewing.glass" },
    });
    click("Add");
    click("Open bunker");

    expect(onChoose).toHaveBeenCalledWith({
      kind: "custom",
      entries: ["org:solana.org", "org:ore.com", "org:chewing.glass"],
    });
  });

  it("joins a list that someone else controls, with its warning", async () => {
    const onChoose = renderPrompt();
    expect(screen.queryByText(/can block every action/)).toBeNull();
    await openAdvanced();
    pick("Join a list that someone else controls");

    expect(screen.getByText(/can block every action/)).toBeTruthy();
    expect(
      (screen.getByRole("button", { name: "Open bunker" }) as HTMLButtonElement).disabled
    ).toBe(true);
    fireEvent.change(screen.getByLabelText("Address of the list"), {
      target: { value: "ScopeAddress" },
    });
    click("Open bunker");

    expect(onChoose).toHaveBeenCalledWith({ kind: "existing", address: "ScopeAddress" });
  });
});
