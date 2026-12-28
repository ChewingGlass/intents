// @vitest-environment jsdom

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";

import { PendingRows } from "@/PendingRows";

afterEach(cleanup);

it("shows the words and the note of a waiting input, and no option", () => {
  render(<PendingRows inputs={[{ key: "minOut", label: "min out", note: "getting a quote…" }]} />);

  const list = screen.getByRole("list", { name: "Waiting for a read" });
  expect(list.textContent).toBe("min outgetting a quote…");
  expect(list.querySelector("[aria-busy=true]")).not.toBeNull();
  expect(screen.queryByRole("option")).toBeNull();
});

it("shows nothing when no input waits", () => {
  const { container } = render(<PendingRows inputs={[]} />);

  expect(container.innerHTML).toBe("");
});
