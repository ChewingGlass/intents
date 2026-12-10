// @vitest-environment jsdom

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { ShellSkeleton } from "@/ShellSkeleton";

afterEach(cleanup);

describe("the shell skeleton", () => {
  it("shows the wallet page's frame as busy", () => {
    render(<ShellSkeleton />);

    expect(screen.getByLabelText("Loading your wallet").getAttribute("aria-busy")).toBe("true");
    expect(screen.getByRole("heading", { name: "Wallet" })).toBeDefined();
    expect(screen.getByText("Available")).toBeDefined();
  });
});
