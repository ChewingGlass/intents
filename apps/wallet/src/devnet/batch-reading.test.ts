import { base58, fromBase58, toBase64 } from "@intents/client/encoding";
import { NOTHING_OFFERED } from "@intents/command/model/offered";
import { BOB, VAULT } from "@intents/command/test/wallet";
import { beforeEach, describe, expect, it, vi } from "vitest";

import {
  openBatches,
  SQUADS_V4,
  type SquadsSettings,
  squadsSettings,
} from "@/devnet/batch-reading";
import { dataView, hash, u32le, u64le, utf8 } from "@/devnet/bytes";
import type { RawAccount } from "@/devnet/rpc";

const NOW_SECONDS = 1_800_000_000;
// biome-ignore lint/security/noSecrets: a public devnet address.
const OPS = "FCr6FRnrhVRFoz35b8P4MUcry1mwBcJXHMMu5YgpEshD";

const chain = vi.hoisted(() => ({
  accounts: new Map<string, unknown>(),
  read: vi.fn<(read: unknown, inputs: unknown) => Promise<unknown>>(),
}));

/// The address of the test's account for `index` and `kind`, which stands in for the PDA.
const addressOf = (index: bigint, kind: "transaction" | "proposal") =>
  base58(Uint8Array.from({ length: 32 }, (_, at) => (at === 0 ? Number(index) : kind.length)));

vi.mock("@/devnet/verifier", () => ({
  programAddress: async (_: string, seeds: Uint8Array[]) => {
    const index = seeds[3];
    if (index === undefined) throw new Error("no index");

    return addressOf(
      dataView(index).getBigUint64(0, true),
      seeds.length === 5 ? "proposal" : "transaction"
    );
  },
}));
vi.mock("@/devnet/rpc", () => ({
  multipleAccounts: async (addresses: string[]) =>
    addresses.map((address) => chain.accounts.get(address) ?? null),
}));
vi.mock("@/devnet/chain-clock", () => ({ chainOrWallNowMs: () => NOW_SECONDS * 1000 }));
vi.mock("@/devnet/reads", () => ({
  offeredRead: () => ({ definition: {}, implementations: [] }),
  readAny: (read: unknown, inputs: unknown) => chain.read(read, inputs),
}));

const joined = (parts: Uint8Array[]) => Uint8Array.from(parts.flatMap((part) => [...part]));

async function squadsAccount(name: string, fields: Uint8Array[]): Promise<RawAccount> {
  const discriminator = (await hash(utf8(`account:${name}`))).subarray(0, 8);

  return {
    owner: SQUADS_V4,
    lamports: 1,
    data: [toBase64(joined([discriminator, ...fields])), "base64"],
  };
}

interface StoredBatch {
  index: bigint;
  size: number;
  executed: number;
  status: number;
  since?: number;
  approved?: string[];
  rejected?: string[];
  cancelled?: string[];
}

const addresses = (list: string[]) => joined([u32le(list.length), ...list.map(fromBase58)]);

async function store(batch: StoredBatch) {
  const { index, size, executed, status } = batch;
  chain.accounts.set(
    addressOf(index, "transaction"),
    await squadsAccount("Batch", [
      fromBase58(OPS),
      fromBase58(BOB),
      u64le(index),
      Uint8Array.of(255, 0, 254),
      u32le(size),
      u32le(executed),
    ])
  );
  chain.accounts.set(
    addressOf(index, "proposal"),
    await squadsAccount("Proposal", [
      fromBase58(OPS),
      u64le(index),
      Uint8Array.of(status),
      u64le(BigInt(batch.since ?? NOW_SECONDS - 100)),
      Uint8Array.of(255),
      addresses(batch.approved ?? []),
      addresses(batch.rejected ?? []),
      addresses(batch.cancelled ?? []),
    ])
  );
}

const settings = (over: Partial<SquadsSettings> = {}): SquadsSettings => ({
  timeLockSeconds: 0,
  transactionIndex: 5n,
  staleTransactionIndex: 0n,
  ...over,
});
const reader = { multisig: OPS, member: VAULT, offered: NOTHING_OFFERED };

const [DRAFT, ACTIVE, APPROVED, EXECUTED] = [0, 1, 3, 5] as const;

describe("openBatches", () => {
  beforeEach(() => {
    chain.accounts.clear();
    chain.read.mockReset().mockResolvedValue({ nextReview: "4" });
  });

  it("reads the size, the votes and the member's recorded review of an active batch", async () => {
    await store({ index: 5n, size: 8, executed: 0, status: ACTIVE, approved: [BOB] });

    expect(await openBatches(reader, settings())).toEqual([
      {
        index: "5",
        transaction: addressOf(5n, "transaction"),
        status: "active",
        description: "a batch of 8 transactions",
        reading: { kind: "described", addresses: [] },
        approvals: [BOB],
        voting: { kind: "known", rejected: [], cancelled: [], executable: false },
        batch: { creator: BOB, size: 8, reviewed: 3, nextExecution: 1 },
      },
    ]);
    expect(chain.read.mock.calls[0]?.[1]).toEqual({
      member: VAULT,
      multisig: OPS,
      transactionIndex: "5",
    });
  });

  it("lists a draft, which only its creator fills", async () => {
    await store({ index: 5n, size: 1, executed: 0, status: DRAFT });

    const [batch] = await openBatches(reader, settings());

    expect(batch?.status).toBe("draft");
    expect(batch?.batch?.creator).toBe(BOB);
  });

  it("says which transaction of a partly executed batch runs next", async () => {
    await store({ index: 2n, size: 3, executed: 2, status: APPROVED, approved: [BOB, VAULT] });

    const [batch] = await openBatches(reader, settings());

    expect(batch?.batch?.nextExecution).toBe(3);
    expect(batch?.voting).toEqual({ kind: "known", rejected: [], cancelled: [], executable: true });
  });

  it("reads each list of votes after the one before it", async () => {
    const votes = { approved: [BOB, VAULT], rejected: [VAULT], cancelled: [BOB] };
    await store({ index: 2n, size: 1, executed: 0, status: APPROVED, ...votes });

    const [batch] = await openBatches(reader, settings());

    expect(batch?.approvals).toEqual([BOB, VAULT]);
    expect(batch?.voting).toMatchObject({ rejected: [VAULT], cancelled: [BOB] });
  });

  it("holds an execution until the time lock passes", async () => {
    await store({ index: 2n, size: 3, executed: 0, status: APPROVED });

    const executable = async (timeLockSeconds: number) =>
      (await openBatches(reader, settings({ timeLockSeconds })))[0]?.voting;

    expect(await executable(101)).toMatchObject({ executable: false });
    expect(await executable(100)).toMatchObject({ executable: true });
  });

  it("keeps only the approved one of the stale batches, and no executed one", async () => {
    await store({ index: 1n, size: 1, executed: 0, status: APPROVED });
    await store({ index: 2n, size: 1, executed: 0, status: ACTIVE });
    await store({ index: 3n, size: 1, executed: 0, status: DRAFT });
    await store({ index: 4n, size: 1, executed: 1, status: EXECUTED });

    const open = await openBatches(reader, settings({ staleTransactionIndex: 3n }));

    expect(open.map(({ index }) => index)).toEqual(["1"]);
  });

  it("keeps a batch whose review does not read, and gives no recorded count", async () => {
    await store({ index: 5n, size: 2, executed: 0, status: ACTIVE });
    chain.read.mockRejectedValue(new Error("the RPC call failed"));

    const [batch] = await openBatches(reader, settings());

    expect(batch?.reading).toEqual({ kind: "unread", reason: "the RPC call failed" });
    expect(batch?.batch).toEqual({ creator: BOB, size: 2, reviewed: null, nextExecution: 1 });
  });
});

describe("squadsSettings", () => {
  it("reads the time lock and the indexes after the threshold", () => {
    const data = joined([
      new Uint8Array(72),
      Uint8Array.of(2, 0),
      u32le(60),
      u64le(7n),
      u64le(6n),
      Uint8Array.of(0),
    ]);

    expect(squadsSettings(data)).toEqual({
      timeLockSeconds: 60,
      transactionIndex: 7n,
      staleTransactionIndex: 6n,
    });
  });
});
