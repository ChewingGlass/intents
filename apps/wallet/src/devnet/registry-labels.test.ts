import { base58, toBase64 } from "@intents/client/encoding";
import { describe, expect, it, vi } from "vitest";

import { dataView, hash, utf8 } from "@/devnet/bytes";
import { readBook } from "@/devnet/registry-labels";
import { accountInfo } from "@/devnet/rpc";
import { programAddress } from "@/devnet/verifier";

vi.mock("@/devnet/rpc", () => ({ accountInfo: vi.fn() }));
vi.mock("@/devnet/verifier", () => ({ programAddress: vi.fn() }));

// biome-ignore lint/security/noSecrets: This is a public program address.
const REGISTRY = "RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky";
const VAULT = new Uint8Array(32).fill(1);
const LABELED = new Uint8Array(32).fill(2);

async function bookData() {
  const nameHash = await hash(utf8(""));
  const bytes = new Uint8Array(112 + 32 + 64);
  bytes.set([66, 216, 161, 228, 157, 235, 55, 252]);
  bytes.set(VAULT, 8);
  bytes.set(VAULT, 40);
  bytes.set(nameHash, 72);
  bytes[104] = 1;
  dataView(bytes).setUint32(108, 32 + 64, true);
  bytes.set(utf8("person"), 112);
  bytes[143] = 6;
  bytes.set(LABELED, 144);
  bytes.set(utf8("bob"), 176);
  bytes.set([0, 3], 206);
  return { bytes, nameHash };
}

describe("the vault label book", () => {
  it("uses the registry book PDA and checks its contents", async () => {
    const { bytes, nameHash } = await bookData();
    vi.mocked(programAddress).mockResolvedValue("book");
    vi.mocked(accountInfo).mockResolvedValue({
      owner: REGISTRY,
      data: [toBase64(bytes), "base64"],
      lamports: 1,
    });

    expect(await readBook(base58(VAULT))).toEqual([
      { name: "bob", address: base58(LABELED), kind: "person" },
    ]);
    expect(programAddress).toHaveBeenCalledWith(REGISTRY, [utf8("labels"), VAULT, nameHash]);
    expect(accountInfo).toHaveBeenCalledWith("book");
  });

  it("rejects account data for another owner", async () => {
    const { bytes } = await bookData();
    bytes[40] = 9;
    vi.mocked(accountInfo).mockResolvedValue({
      owner: REGISTRY,
      data: [toBase64(bytes), "base64"],
      lamports: 1,
    });

    await expect(readBook(base58(VAULT))).rejects.toThrow("label account is invalid");
  });
});
