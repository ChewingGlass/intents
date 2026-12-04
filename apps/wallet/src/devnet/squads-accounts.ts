// Squads v4's accounts in borsh, after each one's Anchor discriminator. The layouts follow the Squads
// v4 program's `state` module, as `intents/crates/squads` reads them.

import { base58, fromBase64 } from "@sdp/intents-client/encoding";

import { fail } from "@/devnet/errors";
import { SQUADS_PROGRAM } from "@/devnet/squads";

// biome-ignore-start lint/security/noSecrets: Anchor's public account discriminators.
const DISCRIMINATORS = {
  multisig: "e07479ba44a14fec",
  proposal: "1a5ebdbb74883521",
  vaultTransaction: "a8faa264510ea2cf",
  configTransaction: "5e080423718b8b70",
  programConfig: "c4d25ae790958c3f",
} as const;
// biome-ignore-end lint/security/noSecrets: Anchor's public account discriminators.

type AccountKind = keyof typeof DISCRIMINATORS;

/// An account as `getMultipleAccounts` gives it in base64.
export interface RawAccount {
  owner: string;
  data: [string, string];
}

export interface SquadsMember {
  address: string;
  permissions: number;
}

export interface MultisigState {
  threshold: number;
  transactionIndex: bigint;
  staleTransactionIndex: bigint;
  members: SquadsMember[];
}

export type ProposalStatus =
  | "draft"
  | "active"
  | "rejected"
  | "approved"
  | "executing"
  | "executed"
  | "cancelled";

const STATUSES: ProposalStatus[] = [
  "draft",
  "active",
  "rejected",
  "approved",
  "executing",
  "executed",
  "cancelled",
];

export interface ProposalState {
  status: ProposalStatus;
  approved: string[];
  rejected: string[];
}

export type ConfigChange =
  | { kind: "addMember"; member: string }
  | { kind: "removeMember"; member: string }
  | { kind: "threshold"; threshold: number }
  | { kind: "timeLock"; seconds: number }
  | { kind: "other" };

/// Reads borsh values in order. A short account fails, so a value is never a guess.
class Reader {
  private at = 0;

  constructor(
    private readonly bytes: Uint8Array,
    private readonly what: string
  ) {}

  take(length: number): Uint8Array {
    if (this.at + length > this.bytes.length)
      fail({ kind: "rpc", method: "getMultipleAccounts", reason: `the ${this.what} is too short` });

    const taken = this.bytes.subarray(this.at, this.at + length);
    this.at += length;
    return taken;
  }

  private view(length: number): DataView {
    const taken = this.take(length);
    return new DataView(taken.buffer, taken.byteOffset, length);
  }

  u8 = () => this.view(1).getUint8(0);
  u16 = () => this.view(2).getUint16(0, true);
  u32 = () => this.view(4).getUint32(0, true);
  u64 = () => this.view(8).getBigUint64(0, true);
  address = () => base58(this.take(32));
  addresses = () => Array.from({ length: this.u32() }, () => this.address());
}

/// The account's kind, from its owner and discriminator, or `null` for any other account.
export function kindOf(account: RawAccount | null): AccountKind | null {
  if (account === null || account.owner !== SQUADS_PROGRAM) return null;

  const head = Array.from(fromBase64(account.data[0]).subarray(0, 8), (byte) =>
    byte.toString(16).padStart(2, "0")
  ).join("");
  const kinds = Object.entries(DISCRIMINATORS).flatMap(([kind, discriminator]) =>
    discriminator === head && isKind(kind) ? [kind] : []
  );

  return kinds[0] ?? null;
}

function isKind(name: string): name is AccountKind {
  return name in DISCRIMINATORS;
}

/// A reader after the discriminator of an account of `kind`.
function reader(account: RawAccount, kind: AccountKind): Reader {
  const read = new Reader(fromBase64(account.data[0]), kind);
  read.take(8);
  return read;
}

/// Skips the create key and the config authority.
export function decodeMultisig(account: RawAccount): MultisigState {
  const read = reader(account, "multisig");
  read.take(64);
  const threshold = read.u16();
  read.u32();
  const transactionIndex = read.u64();
  const staleTransactionIndex = read.u64();
  if (read.u8() === 1) read.take(32);
  read.u8();

  const members = Array.from({ length: read.u32() }, () => ({
    address: read.address(),
    permissions: read.u8(),
  }));

  return { threshold, transactionIndex, staleTransactionIndex, members };
}

/// Skips the multisig and the transaction index.
export function decodeProposal(account: RawAccount): ProposalState {
  const read = reader(account, "proposal");
  read.take(40);
  const status = STATUSES[read.u8()];
  if (status === undefined)
    return fail({
      kind: "rpc",
      method: "getMultipleAccounts",
      reason: "a proposal status is unknown",
    });
  // `Executing` is the one status without a timestamp.
  if (status !== "executing") read.take(8);
  read.u8();

  return { status, approved: read.addresses(), rejected: read.addresses() };
}

/// The changes a config transaction makes, after its multisig, creator, index and bump. A spending
/// limit's change has a long layout, so the list stops there with `other`.
export function decodeConfigChanges(account: RawAccount): ConfigChange[] {
  const read = reader(account, "configTransaction");
  read.take(32 + 32 + 8 + 1);
  const count = read.u32();
  const changes: ConfigChange[] = [];

  for (let index = 0; index < count; index++) {
    const change = configChange(read);
    changes.push(change);
    if (change.kind === "other") break;
  }

  return changes;
}

function configChange(read: Reader): ConfigChange {
  switch (read.u8()) {
    case 0: {
      const member = read.address();
      read.u8();
      return { kind: "addMember", member };
    }
    case 1:
      return { kind: "removeMember", member: read.address() };
    case 2:
      return { kind: "threshold", threshold: read.u16() };
    case 3:
      return { kind: "timeLock", seconds: read.u32() };
    default:
      return { kind: "other" };
  }
}

/// The treasury that takes Squads' creation fee, after the authority and the fee.
export function decodeTreasury(account: RawAccount): string {
  const read = reader(account, "programConfig");
  read.take(32 + 8);
  return read.address();
}
