// @vitest-environment jsdom

import { BOB } from "@intents/command/test/wallet";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { AddContact, MAX_CONTACT_NAME } from "@/AddContact";
import { labelRow } from "@/devnet/book-label";
import { installDomStubs } from "@/test/dom";

vi.mock("@/devnet/book-label", () => ({ labelRow: vi.fn() }));
vi.mock("@/devnet/session-context", () => ({
  useSession: () => ({ owner: { address: "Owner" } }),
}));

const LANDED = { activity: {}, kept: [] };
// biome-ignore lint/security/noSecrets: a public devnet address.
const NEW_ADDRESS = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";
const BOOK = [{ name: "bob", address: BOB, kind: "person" }];
const commands = { context: {} as never, onStart: () => undefined };

beforeEach(() => {
  installDomStubs();
  vi.mocked(labelRow).mockReset();
  vi.mocked(labelRow).mockResolvedValue(LANDED as never);
});
afterEach(cleanup);

function renderAdd(onLanded = vi.fn(), offered = true) {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <AddContact book={BOOK} commands={commands} offered={offered} onLanded={onLanded} />
    </QueryClientProvider>
  );
  fireEvent.click(screen.getByRole("button", { name: "Add contact" }));

  return onLanded;
}

const submit = () => screen.getAllByRole("button", { name: "Add contact" }).at(-1);

describe("adding a contact", () => {
  it("opens a form from the plus button", () => {
    renderAdd();

    expect(screen.getByLabelText("Name")).toBeTruthy();
    expect(screen.getByLabelText("Address or contact")).toBeTruthy();
  });

  it("shows each problem inline and signs nothing", () => {
    renderAdd();
    fireEvent.change(screen.getByLabelText("Name"), {
      target: { value: "x".repeat(MAX_CONTACT_NAME + 1) },
    });
    fireEvent.change(screen.getByLabelText("Address or contact"), { target: { value: "nope" } });
    const button = submit();
    if (button !== undefined) fireEvent.click(button);

    expect(screen.getByText(`A name has 1 to ${MAX_CONTACT_NAME} characters.`)).toBeTruthy();
    expect(screen.getByText("Enter an address or the name of a contact.")).toBeTruthy();
    expect(labelRow).not.toHaveBeenCalled();
  });

  it("refuses a name that the book holds", () => {
    renderAdd();
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "bob" } });
    fireEvent.change(screen.getByLabelText("Address or contact"), {
      target: { value: NEW_ADDRESS },
    });
    const button = submit();
    if (button !== undefined) fireEvent.click(button);

    expect(screen.getByText("You already have a contact with this name.")).toBeTruthy();
    expect(labelRow).not.toHaveBeenCalled();
  });

  it("runs the label flow for an address and reports the landing", async () => {
    const onLanded = renderAdd();
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "alice" } });
    fireEvent.change(screen.getByLabelText("Address or contact"), {
      target: { value: NEW_ADDRESS },
    });
    const button = submit();
    if (button !== undefined) fireEvent.click(button);

    await waitFor(() => expect(onLanded).toHaveBeenCalledWith(LANDED));
    expect(labelRow).toHaveBeenCalledWith(expect.anything(), commands.context, {
      kind: "address",
      address: NEW_ADDRESS,
      name: "alice",
    });
  });

  it("resolves the name of an existing contact to its address", async () => {
    renderAdd();
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "robert" } });
    fireEvent.change(screen.getByLabelText("Address or contact"), { target: { value: "bob" } });
    const button = submit();
    if (button !== undefined) fireEvent.click(button);

    await waitFor(() => expect(labelRow).toHaveBeenCalled());
    expect(vi.mocked(labelRow).mock.calls[0]?.[2]).toEqual({
      kind: "address",
      address: BOB,
      name: "robert",
    });
  });

  it("waits for the registry's definitions before it signs, and says so", () => {
    renderAdd(vi.fn(), false);

    expect((submit() as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("Waiting for the registry…")).toBeTruthy();
  });

  it("says nothing about the registry once its definitions load", () => {
    renderAdd();

    expect(screen.queryByText("Waiting for the registry…")).toBeNull();
  });
});
