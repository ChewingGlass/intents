// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { ActivityList } from "@/Activity";
import { testWallet } from "@/test/wallet";

const history = vi.hoisted(() => ({ refetch: vi.fn() }));

vi.mock("@/devnet/queries", () => ({
  useHistory: () => ({
    data: undefined,
    error: new Error("timed out"),
    isError: true,
    isPending: false,
    isSuccess: false,
    isRefetching: false,
    hasNextPage: false,
    refetch: history.refetch,
  }),
}));

afterEach(cleanup);

it("reads the activity again when the person asks after devnet did not answer", () => {
  render(<ActivityList vault="Vault" activity={[]} wallet={testWallet()} emptyText="Nothing" />);

  expect(screen.getByText(/Devnet did not answer/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));

  expect(history.refetch).toHaveBeenCalledTimes(1);
});
