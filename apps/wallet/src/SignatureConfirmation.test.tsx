// @vitest-environment jsdom

import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { confirmTexts } from "@/devnet/signature-confirmation";
import { SignatureConfirmation } from "@/SignatureConfirmation";
import { installDomStubs } from "@/test/dom";

const TEXT = "chewing.glass/system.token.transfer@1.0.0\n\ntransfer 0.5 SOL";

beforeEach(() => {
  installDomStubs();
  render(<SignatureConfirmation />);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const ask = (...texts: string[]) => {
  let answer: Promise<boolean> = Promise.resolve(false);
  act(() => {
    answer = confirmTexts(texts);
  });

  return answer;
};

describe("the signature confirmation", () => {
  it("shows the text and resolves true when the owner approves", async () => {
    const answer = ask(TEXT);

    expect(await screen.findByText(/transfer 0.5 SOL/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Sign with passkey" }));

    expect(await answer).toBe(true);
  });

  it("resolves false when the owner cancels", async () => {
    const answer = ask(TEXT);

    await screen.findByText(/transfer 0.5 SOL/);
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(await answer).toBe(false);
  });

  it("shows a second request after the first", async () => {
    const first = ask("first text");
    const second = ask("second text");

    await screen.findByText("first text");
    expect(screen.queryByText("second text")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Sign with passkey" }));
    expect(await first).toBe(true);

    await screen.findByText("second text");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(await second).toBe(false);
  });
});
