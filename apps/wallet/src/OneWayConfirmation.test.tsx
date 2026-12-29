// @vitest-environment jsdom

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { confirmOneWay, shownOneWay } from "@/devnet/one-way-confirmation";
import type { OneWayConfirmation as OneWayChange } from "@/devnet/scope-lockout";
import { OneWayConfirmation, OneWayNotice } from "@/OneWayWarning";
import { installDomStubs } from "@/test/dom";

const CONTROLLER = "Controller111111111111111111111111111111111";

const GIVE_CONTROL: OneWayChange = {
  bunker: "Savings",
  outcome: {
    kind: "oneWay",
    lost: ["Change its own list. Only the address that gets control can."],
    still: [
      { label: "Can still send", answer: "yes, to anyone" },
      { label: "Can still change its list", answer: "no. Only the address that gets control can." },
    ],
    handovers: [{ kind: "authority", address: CONTROLLER }],
  },
};

beforeEach(() => {
  installDomStubs();
  render(<OneWayConfirmation />);
});

afterEach(() => {
  act(() => shownOneWay()?.settle(false));
  cleanup();
  vi.unstubAllGlobals();
});

const ask = (change: OneWayChange) => {
  let answer: Promise<boolean> = Promise.resolve(false);
  act(() => {
    answer = confirmOneWay(change);
  });

  return answer;
};

const signButton = () =>
  screen.getByRole("button", { name: "Sign this change" }) as HTMLButtonElement;

describe("the one-way confirmation", () => {
  it("says what can never be done again, who takes control, and what the bunker can still do", async () => {
    void ask(GIVE_CONTROL);

    expect(await screen.findByText("This cannot be undone")).toBeTruthy();
    expect(screen.getByText("After you sign, Savings can never:")).toBeTruthy();
    expect(screen.getByText(GIVE_CONTROL.outcome.lost[0] ?? "")).toBeTruthy();
    expect(screen.getByText(CONTROLLER)).toBeTruthy();
    expect(screen.getByText(/cannot check what the owner of that address will do/)).toBeTruthy();
    expect(screen.getByText("yes, to anyone")).toBeTruthy();
  });

  it("signs only once the owner types the bunker's name", async () => {
    const answer = ask(GIVE_CONTROL);
    const field = await screen.findByLabelText("Type Savings to confirm");

    expect(signButton().disabled).toBe(true);
    fireEvent.change(field, { target: { value: "savings" } });
    expect(signButton().disabled).toBe(true);
    fireEvent.change(field, { target: { value: "Savings" } });
    expect(signButton().disabled).toBe(false);
    fireEvent.click(signButton());

    expect(await answer).toBe(true);
  });

  it("answers false when the owner cancels", async () => {
    const answer = ask(GIVE_CONTROL);

    await screen.findByText("This cannot be undone");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(await answer).toBe(false);
  });

  it("starts the next request with an empty name", async () => {
    const first = ask(GIVE_CONTROL);
    const second = ask(GIVE_CONTROL);
    fireEvent.change(await screen.findByLabelText("Type Savings to confirm"), {
      target: { value: "Savings" },
    });
    fireEvent.click(signButton());
    expect(await first).toBe(true);

    await screen.findByText("This cannot be undone");
    expect(signButton().disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(await second).toBe(false);
  });
});

describe("the warning above the signed text", () => {
  it("shows the same warning", () => {
    cleanup();
    render(<OneWayNotice change={GIVE_CONTROL} />);

    expect(screen.getByText("This cannot be undone")).toBeTruthy();
    expect(screen.getByText(CONTROLLER)).toBeTruthy();
  });
});
