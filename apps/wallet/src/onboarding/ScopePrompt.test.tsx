// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { ScopePrompt } from "@/onboarding/ScopePrompt";
import { installDomStubs } from "@/test/dom";

afterEach(cleanup);

function renderPrompt() {
  installDomStubs();
  const onChoose = vi.fn();
  render(<ScopePrompt onChoose={onChoose} />);

  return onChoose;
}

const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const pick = (name: string) => fireEvent.click(screen.getByRole("radio", { name }));

describe("the scope prompt of a connected wallet", () => {
  it("preselects the default scope and opens the bunker with one click", () => {
    const onChoose = renderPrompt();
    expect((screen.getByRole("radio", { name: "Default" }) as HTMLInputElement).ariaChecked).toBe(
      "true"
    );

    click("Open bunker");

    expect(onChoose).toHaveBeenCalledExactlyOnceWith({ kind: "default" });
  });

  it("starts custom entries from the defaults and refuses a list that strands the bunker", () => {
    const onChoose = renderPrompt();
    pick("Custom entries");
    expect(screen.getByText("org:solana.org")).toBeTruthy();

    click("Remove org:chewing.glass");
    expect(screen.getByRole("alert").textContent).toContain("scope.widen");
    expect(
      (screen.getByRole("button", { name: "Open bunker" }) as HTMLButtonElement).disabled
    ).toBe(true);

    fireEvent.change(screen.getByLabelText("Entry to add"), { target: { value: "org:ore.com" } });
    click("Add");
    fireEvent.change(screen.getByLabelText("Entry to add"), {
      target: { value: "org:chewing.glass" },
    });
    click("Add");
    click("Open bunker");

    expect(onChoose).toHaveBeenCalledWith({
      kind: "custom",
      entries: ["org:solana.org", "org:ore.com", "org:chewing.glass"],
    });
  });

  it("needs a scope address for an existing scope", () => {
    const onChoose = renderPrompt();
    pick("Existing scope");
    expect(
      (screen.getByRole("button", { name: "Open bunker" }) as HTMLButtonElement).disabled
    ).toBe(true);

    fireEvent.change(screen.getByLabelText("Scope address"), { target: { value: "ScopeAddress" } });
    click("Open bunker");

    expect(onChoose).toHaveBeenCalledWith({ kind: "existing", address: "ScopeAddress" });
  });

  it("warns that the authority of an existing scope can change it", () => {
    renderPrompt();
    expect(screen.queryByText(/can block every action/)).toBeNull();

    pick("Existing scope");

    expect(screen.getByText(/can block every action/)).toBeTruthy();
  });
});
