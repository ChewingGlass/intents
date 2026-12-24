import { beforeEach, describe, expect, it, vi } from "vitest";
import { OWNER_ED25519, type Owner } from "@/devnet/owner";
import { openWallet } from "@/devnet/session";

const calls = vi.hoisted(() => ({
  lamports: vi.fn(),
  createWallet: vi.fn(),
  sendCompiledFromWallet: vi.fn(),
}));

vi.mock("@/devnet/rpc", () => ({ lamports: calls.lamports, sleep: vi.fn() }));
vi.mock("@/devnet/vector", () => ({ createWallet: calls.createWallet }));
vi.mock("@/devnet/transfer", () => ({ sendCompiledFromWallet: calls.sendCompiledFromWallet }));
vi.mock("@/devnet/wallet-records", () => ({ recordWallet: vi.fn() }));

const owner = {
  address: "owner",
  kind: OWNER_ED25519,
  wallet: { name: "Test key" },
} as unknown as Owner;
const wallet = { address: "wallet" };

beforeEach(() => {
  vi.clearAllMocks();
  calls.createWallet.mockResolvedValue({ wallet, messages: ["create"] });
});

describe("the open of an Ed25519 owner's account", () => {
  it("names the owner's address when the owner holds too little SOL", async () => {
    calls.lamports.mockResolvedValue(0);

    await expect(openWallet(owner, 0, null)).rejects.toThrow(/Send 0\.08 SOL to owner/);
    expect(calls.sendCompiledFromWallet).not.toHaveBeenCalled();
  });

  it("counts what the create sends to the vault", async () => {
    calls.lamports.mockResolvedValue(10_000_000);

    await expect(openWallet(owner, 0, null, 9_000_000n)).rejects.toThrow(/too little/);
  });

  it("sends the create when the owner can pay for it", async () => {
    calls.lamports.mockResolvedValue(80_000_000);

    await expect(openWallet(owner, 0, null)).resolves.toBe(wallet);
    expect(calls.sendCompiledFromWallet).toHaveBeenCalledWith(owner, "create");
  });
});
