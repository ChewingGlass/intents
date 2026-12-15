// Builds the v1 messages that the review tests read, as the service compiles them.

import { base58, fromBase58, toBase64 } from "#/encoding";
import type { DecodedInstruction } from "#/v1-message";

export const PAYER = base58(new Uint8Array(32).fill(9));
const EXTRA_SIGNER = base58(new Uint8Array(32).fill(5));

export type Account = { address: string; signer: boolean; writable: boolean };

/// A v1 message of `instructions` that `payer` signs, as the service compiles it.
export function v1Message(
  instructions: readonly DecodedInstruction[],
  { computeUnitLimit = 1_400_000, priorityFee = 0n, extraSigner = false, payer = PAYER } = {}
): string {
  const roles = new Map<string, Account>([
    [payer, { address: payer, signer: true, writable: true }],
  ]);
  const programs = instructions.map((instruction) => ({
    address: instruction.program,
    signer: false,
    writable: false,
  }));
  for (const account of [...instructions.flatMap((i) => i.accounts), ...programs]) {
    const known = roles.get(account.address);
    roles.set(account.address, {
      address: account.address,
      signer: (known?.signer ?? false) || account.signer,
      writable: (known?.writable ?? false) || account.writable,
    });
  }

  if (extraSigner)
    roles.set(EXTRA_SIGNER, { address: EXTRA_SIGNER, signer: true, writable: false });
  const rank = (a: Account) => (a.signer ? 0 : 2) + (a.writable ? 0 : 1);
  const accounts = [...roles.values()].sort((a, b) =>
    a.address === payer ? -1 : b.address === payer ? 1 : rank(a) - rank(b)
  );
  const signers = accounts.filter((a) => a.signer);
  const index = (address: string) => accounts.findIndex((a) => a.address === address);
  const u32 = (value: number) => [
    value & 255,
    (value >> 8) & 255,
    (value >> 16) & 255,
    value >>> 24,
  ];
  const u64 = (value: bigint) =>
    Array.from({ length: 8 }, (_, at) => Number((value >> BigInt(8 * at)) & 255n));
  const bytes = [
    0x81,
    signers.length,
    signers.filter((a) => !a.writable).length,
    accounts.filter((a) => !a.signer && !a.writable).length,
    ...u32(0b11111),
    ...new Array(32).fill(1),
    instructions.length,
    accounts.length,
    ...accounts.flatMap((a) => [...fromBase58(a.address)]),
    ...u64(priorityFee),
    ...u32(computeUnitLimit),
    ...u32(64 * 1024 * 1024),
    ...u32(256 * 1024),
    ...instructions.flatMap((i) => [
      index(i.program),
      i.accounts.length,
      i.data.length & 255,
      i.data.length >> 8,
    ]),
    ...instructions.flatMap((i) => [...i.accounts.map((a) => index(a.address)), ...i.data]),
  ];

  return toBase64(Uint8Array.from(bytes));
}

export const account = (address: string, signer: boolean, writable: boolean): Account => ({
  address,
  signer,
  writable,
});
