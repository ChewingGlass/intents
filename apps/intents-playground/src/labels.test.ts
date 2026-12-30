import { describe, expect, it } from "vitest";
import {
  batches,
  bookProblem,
  kindProblem,
  labelProblem,
  labelsAddRequest,
  missingFrom,
  ownLabelProblem,
} from "@/labels";

const entry = (address: string, label: string) => ({ address, label, kind: "wallet" });

describe("labels", () => {
  it("refuses a label that the registry refuses", () => {
    expect(labelProblem("Treasury")).toBeNull();
    expect(labelProblem("")).not.toBeNull();
    expect(labelProblem("a|b")).not.toBeNull();
    expect(labelProblem(" padded")).not.toBeNull();
    expect(labelProblem("x".repeat(31))).not.toBeNull();
    expect(labelProblem("My Scope")).not.toBeNull();
    expect(labelProblem("none")).not.toBeNull();
  });

  it("refuses a kind outside a to z, 0 to 9 and dots", () => {
    expect(kindProblem("wallet")).toBeNull();
    expect(kindProblem("Wallet")).not.toBeNull();
  });

  it("reserves my vault and Vault N for the owner of the book", () => {
    expect(ownLabelProblem(entry("owner", "My Vault"), "owner")).toBeNull();
    expect(ownLabelProblem(entry("other", "My Vault"), "owner")).not.toBeNull();
    expect(ownLabelProblem(entry("other", "vault 12"), "owner")).not.toBeNull();
  });

  it("skips an address that the book labels and a label that the book gives away", () => {
    const book = [entry("a", "Alice")];
    const missing = missingFrom(book, [
      entry("a", "Other"),
      entry("b", "Alice"),
      entry("c", "Carol"),
    ]);

    expect(missing).toEqual([entry("c", "Carol")]);
    expect(bookProblem(book, entry("b", "Alice"))).not.toBeNull();
  });

  it("groups entries into intents of at most six", () => {
    const entries = Array.from({ length: 13 }, (_, at) => entry(`a${at}`, `L${at}`));

    expect(batches(entries).map((group) => group.length)).toEqual([6, 6, 1]);
  });

  it("writes one labels.add into the book of the system wallet, paid by the owner", () => {
    const request = labelsAddRequest("system", "owner", [entry("a", "Alice")]);

    expect(request.payers).toEqual({ fee: "owner" });
    expect(request.intents[0]?.inputs).toEqual({
      owner: "system",
      addresses: ["a"],
      labels: ["Alice"],
      kinds: ["wallet"],
    });
  });
});
