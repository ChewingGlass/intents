// @vitest-environment jsdom

import { VAULT } from "@intents/command/test/wallet";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { NameBunkerButton, NameBunkerCallout } from "@/NameBunker";
import { installDomStubs } from "@/test/dom";
import { testRowCommands } from "@/test/wallet";

const onStart = vi.fn();
const props = {
  vault: VAULT,
  fallbackName: "Bunker 0",
  commands: testRowCommands(onStart),
};

beforeEach(() => {
  installDomStubs();
  localStorage.clear();
  onStart.mockClear();
});
afterEach(cleanup);

describe("NameBunkerButton", () => {
  it("starts the label command for the vault with the fallback name", () => {
    render(<NameBunkerButton {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Name this bunker" }));

    expect(onStart).toHaveBeenCalledTimes(1);
    expect(onStart.mock.calls[0]?.[0].text).toBe(`label ${VAULT} as "Bunker 0"`);
  });
});

describe("NameBunkerCallout", () => {
  it("offers the name, and hides for good once dismissed", () => {
    const { unmount } = render(<NameBunkerCallout {...props} />);
    expect(screen.getByText("This bunker has no name onchain")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByText("This bunker has no name onchain")).toBeNull();

    unmount();
    render(<NameBunkerCallout {...props} />);
    expect(screen.queryByText("This bunker has no name onchain")).toBeNull();
  });
});
