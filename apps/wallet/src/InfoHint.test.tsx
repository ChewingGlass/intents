// @vitest-environment jsdom

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { InfoHint } from "@/InfoHint";
import { installDomStubs } from "@/test/dom";

const TEXT = "A cap limits how much of a token leaves this bunker over time.";

/// Longer than the design system's tooltip delay.
const HOVER_DELAY_MS = 1000;

const shown = () => screen.queryAllByText(TEXT).filter((node) => !node.hidden).length > 0;

async function tap(button: HTMLElement) {
  await act(async () => {
    fireEvent.pointerDown(button, { pointerType: "touch" });
    button.focus();
    fireEvent.pointerUp(button, { pointerType: "touch" });
    fireEvent.click(button);
  });
}

describe("an info hint", () => {
  beforeEach(installDomStubs);
  afterEach(cleanup);

  it("names its text for a screen reader without showing it", () => {
    render(<InfoHint label="About: Spending caps">{TEXT}</InfoHint>);

    const button = screen.getByRole("button", { name: "About: Spending caps" });
    expect(button.getAttribute("aria-describedby")).not.toBeNull();
    expect(shown()).toBe(false);
  });

  it("opens on a tap and closes on a second tap", async () => {
    render(<InfoHint label="About: Spending caps">{TEXT}</InfoHint>);
    const button = screen.getByRole("button", { name: "About: Spending caps" });

    await tap(button);
    expect(shown()).toBe(true);

    await tap(button);
    expect(shown()).toBe(false);
  });

  it("stays open when a click follows the hover that opened it", async () => {
    render(<InfoHint label="About: Spending caps">{TEXT}</InfoHint>);
    const button = screen.getByRole("button", { name: "About: Spending caps" });

    await act(async () => {
      fireEvent.pointerEnter(button, { pointerType: "mouse" });
      fireEvent.mouseEnter(button);
      fireEvent.mouseMove(button);
      await new Promise((resolve) => setTimeout(resolve, HOVER_DELAY_MS));
    });
    expect(shown()).toBe(true);

    await act(async () => {
      fireEvent.pointerDown(button, { pointerType: "mouse" });
      fireEvent.pointerUp(button, { pointerType: "mouse" });
      fireEvent.click(button);
    });
    expect(shown()).toBe(true);
  });

  it("closes on Escape", async () => {
    render(<InfoHint label="About: Spending caps">{TEXT}</InfoHint>);
    const button = screen.getByRole("button", { name: "About: Spending caps" });

    await tap(button);
    await act(async () => {
      fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    });
    expect(shown()).toBe(false);
  });
});
