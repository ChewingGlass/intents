import { ServiceError } from "@intents/client/service";
import { NOTHING_OFFERED } from "@intents/command/model/offered";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { Proposal } from "@/data";
import { readMultisig } from "@/devnet/multisig-reading";
import type { OfferedRead, ReadOutputs } from "@/devnet/reads";
import { serviceCall } from "@/devnet/service-call";

// The devnet multisig "Ops", with a stored transaction 3 that the builder refuses to read.

// biome-ignore lint/security/noSecrets: a public devnet address.
const OPS = "FCr6FRnrhVRFoz35b8P4MUcry1mwBcJXHMMu5YgpEshD";
// biome-ignore lint/security/noSecrets: a public devnet address.
const OPS_VAULT = "7fCbwmVNhpJKhufkwPSPGzVMT6dwP8aNoveBhzaUtFBY";
// biome-ignore lint/security/noSecrets: a public devnet address.
const TRANSACTION_3 = "BFGsNw4BLhTokBKYaHPnDKkc6j2U8krkbrKSp4cbHvxy";
// biome-ignore lint/security/noSecrets: a public devnet address.
const MEMBER = "FKcp37wZubqWYNNa75QJLcXxXxiZYDLwwuRYLardhZqR";
// biome-ignore lint/security/noSecrets: a public devnet address.
const OTHER_MEMBER = "8W3jEC7331HPUY9G7Kuv7Q49KLuX7LneWz4PQ2tQLmfm";
// biome-ignore lint/security/noSecrets: the Squads v4 program address.
const SQUADS_V4 = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";
const OPS_DATA = `4HR5ukShT+wTdgdQD5acJg/hj7MPD1i9VxUZTu8/TeFEmcBPAG9JdAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAQAAAAAAAwAAAAAAAAAAAAAAAAAAAAD+AgAAAG9yvJAfB8NI3b1TM4YUYbxgp7C+NScVM+qm2r/huA8AB9TIkClV3Ur0zjTuK3yNd4wgkwnumyA0U1xDnf1gBWRYBwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA`;

const ANOTHER_TRANSACTION = "11111111111111111111111111111112";
const UNCHECKED_TRANSACTION = "11111111111111111111111111111113";

const BAD_ACCOUNT = {
  code: "badAccount",
  message: "a Squads account has data that the builder cannot read",
};

const UNCHECKED = {
  code: "unchecked",
  message:
    "the transaction does not store one registry execute, so it was proposed outside the registry",
};

const STATE: ReadOutputs = {
  members: [OTHER_MEMBER, MEMBER],
  permissions: ["7", "7"],
  threshold: "1",
  timeLock: "0",
  configAuthority: "11111111111111111111111111111111",
  nextTransactionIndex: "4",
  vault: OPS_VAULT,
};

const PROPOSALS: ReadOutputs = {
  firstIndex: "1",
  indexes: ["3"],
  statuses: ["approved"],
  approvalCounts: ["1"],
  approvers: [MEMBER],
  transactions: [TRANSACTION_3],
  changes: [""],
  rejectionCounts: ["0"],
  rejecters: [],
  cancellationCounts: ["0"],
  cancellers: [],
  executable: [true],
};

const storedIntent = vi.fn<() => Promise<ReadOutputs>>();
const proposals = vi.fn<() => ReadOutputs>(() => PROPOSALS);

const batches = vi.fn<() => Promise<Proposal[]>>(() => Promise.resolve([]));

vi.mock("@/devnet/batch-reading", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/devnet/batch-reading")>()),
  openBatches: () => batches(),
}));
vi.mock("@/devnet/reads", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/devnet/reads")>()),
  offeredRead: (_: unknown, name: string) => ({ definition: { id: name }, implementations: [] }),
  listRead: () => ({ definition: { id: "multisig.proposals" }, implementations: [] }),
  readAny: (read: OfferedRead) => {
    switch (read.definition.id) {
      case "multisig.state":
        return Promise.resolve(STATE);
      case "multisig.proposals":
        return Promise.resolve(proposals());
      default:
        return storedIntent();
    }
  },
}));
vi.mock("@/devnet/rpc", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/devnet/rpc")>()),
  accountInfo: () =>
    Promise.resolve({
      owner: SQUADS_V4,
      data: [OPS_DATA, "base64"],
    }),
  multipleAccounts: (addresses: string[]) => Promise.resolve(addresses.map(() => null)),
  lamports: () => Promise.resolve(0),
}));
vi.mock("@/devnet/verifier", () => ({ programAddress: () => Promise.resolve(OPS_VAULT) }));
vi.mock("@/devnet/holdings", () => ({ tokenBalances: () => Promise.resolve([]) }));
vi.mock("@/devnet/token-names", () => ({
  tokenNames: () => Promise.resolve({ info: () => ({}) }),
}));

/// The failure that a read of the service gives for `details`, as the page's reads give it.
const serviceFailure = (message: string, details: unknown): Promise<unknown> =>
  serviceCall(() => Promise.reject(new ServiceError(422, "plan", message, details))).catch(
    (error: unknown) => error
  );

describe("readMultisig", () => {
  beforeEach(() => storedIntent.mockReset());

  it("keeps the multisig when the builder refuses a stored transaction, and marks it stale", async () => {
    storedIntent.mockRejectedValueOnce(
      await serviceFailure(`the builder refused: badAccount: ${BAD_ACCOUNT.message}`, {
        refusal: BAD_ACCOUNT,
      })
    );

    const multisig = await readMultisig(OPS, MEMBER, NOTHING_OFFERED);

    expect(multisig.vault).toBe(OPS_VAULT);
    expect(multisig.threshold).toBe(1);
    expect(multisig.proposals).toEqual([
      expect.objectContaining({
        index: "3",
        transaction: TRANSACTION_3,
        description: "a stored transaction that the builder cannot read",
        reading: { kind: "stale", reason: BAD_ACCOUNT.message },
      }),
    ]);
  });

  it("keeps the multisig when a stored transaction does not read, and reads it again", async () => {
    proposals.mockReturnValue({ ...PROPOSALS, transactions: [ANOTHER_TRANSACTION] });
    storedIntent
      .mockRejectedValueOnce(await serviceFailure("the RPC call failed", null))
      .mockResolvedValueOnce({
        intent: { interface: "a/b@1", display: "send 1 SOL" },
      });

    const first = await readMultisig(OPS, MEMBER, NOTHING_OFFERED);
    const second = await readMultisig(OPS, MEMBER, NOTHING_OFFERED);

    expect(first.proposals[0]?.reading).toEqual({ kind: "unread", reason: "the RPC call failed" });
    expect(second.proposals[0]?.description).toBe("send 1 SOL");
  });

  it("names a transaction that is not one `execute` as proposed outside the registry", async () => {
    proposals.mockReturnValue({ ...PROPOSALS, transactions: [UNCHECKED_TRANSACTION] });
    storedIntent.mockRejectedValueOnce(
      await serviceFailure(`the builder refused: unchecked: ${UNCHECKED.message}`, {
        refusal: UNCHECKED,
      })
    );

    const multisig = await readMultisig(OPS, MEMBER, NOTHING_OFFERED);

    expect(multisig.proposals[0]).toMatchObject({
      description: "a transaction proposed outside the registry",
      reading: { kind: "unchecked" },
    });
  });

  it("gives each proposal its own rejecters and cancellers", async () => {
    proposals.mockReturnValue({
      ...PROPOSALS,
      indexes: ["3", "2"],
      statuses: ["approved", "active"],
      approvalCounts: ["1", "0"],
      transactions: [TRANSACTION_3, ANOTHER_TRANSACTION],
      changes: ["a change", "a change"],
      rejectionCounts: ["0", "1"],
      rejecters: [MEMBER],
      cancellationCounts: ["1", "0"],
      cancellers: [OTHER_MEMBER],
      executable: [true, false],
    });

    const multisig = await readMultisig(OPS, MEMBER, NOTHING_OFFERED);

    expect(multisig.proposals.map(({ voting }) => voting)).toEqual([
      { kind: "known", rejected: [], cancelled: [OTHER_MEMBER], executable: true },
      { kind: "known", rejected: [MEMBER], cancelled: [], executable: false },
    ]);
  });

  it("keeps a proposal with an unknown status, and the first index that the list covers", async () => {
    proposals.mockReturnValue({
      ...PROPOSALS,
      firstIndex: "2",
      statuses: ["unknown"],
      changes: ["a transaction of a kind that this list cannot read"],
    });

    const multisig = await readMultisig(OPS, MEMBER, NOTHING_OFFERED);

    expect(multisig.firstListedIndex).toBe("2");
    expect(multisig.proposals).toEqual([
      expect.objectContaining({ index: "3", status: "unknown", batch: null }),
    ]);
  });

  it("lists a batch once, with the progress that its accounts give", async () => {
    const batch: Proposal = {
      index: "3",
      transaction: TRANSACTION_3,
      status: "active",
      description: "a batch of 2 transactions",
      reading: { kind: "described", addresses: [] },
      approvals: [],
      voting: { kind: "unknown" },
      batch: { creator: MEMBER, size: 2, reviewed: 0, nextExecution: 1 },
    };
    proposals.mockReturnValue({ ...PROPOSALS, changes: ["a batch"] });
    batches.mockResolvedValueOnce([batch]);

    const multisig = await readMultisig(OPS, MEMBER, NOTHING_OFFERED);

    expect(multisig.proposals).toEqual([batch]);
  });
});
