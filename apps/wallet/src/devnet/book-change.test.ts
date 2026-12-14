import { describe, expect, it, vi } from "vitest";

import { bookFingerprint, sendingSignedWithBook } from "@/devnet/book-change";
import { DevnetError, fail } from "@/devnet/errors";
import { readBook } from "@/devnet/registry-labels";

vi.mock("@/devnet/registry-labels", () => ({ readBook: vi.fn() }));

const VAULT = "vault";
const ALICE = { address: "alice-old", name: "alice", kind: "wallet" };
const SIGNED_BOOK = bookFingerprint([ALICE]);

const staleNonce = () => fail({ kind: "staleNonce" });

async function failureOf(send: () => Promise<unknown>): Promise<string> {
  const error = await sendingSignedWithBook(VAULT, SIGNED_BOOK, send).catch((caught) => caught);
  return error instanceof DevnetError ? error.failure.kind : String(error);
}

describe("a text signed before the vault's book changed", () => {
  it("names the book change when the book moved since the plan", async () => {
    vi.mocked(readBook).mockResolvedValue([{ ...ALICE, address: "alice-new" }]);

    expect(await failureOf(async () => staleNonce())).toBe("bookChanged");
  });

  it("keeps the lane's own failure when the book is the same", async () => {
    vi.mocked(readBook).mockResolvedValue([ALICE]);

    expect(await failureOf(async () => staleNonce())).toBe("staleNonce");
  });

  it("reads the book only when the service refuses the nonce", async () => {
    vi.mocked(readBook).mockClear();

    expect(await failureOf(async () => fail({ kind: "wallet", reason: "no" }))).toBe("wallet");
    expect(await sendingSignedWithBook(VAULT, SIGNED_BOOK, async () => "landed")).toBe("landed");
    expect(readBook).not.toHaveBeenCalled();
  });
});
