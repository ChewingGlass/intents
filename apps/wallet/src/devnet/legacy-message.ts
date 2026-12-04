// A legacy message of instructions that the page builds itself, for an account that no intent
// creates yet. The fee payer is the first key. The runtime reads the keys in four groups: writable
// signers, readonly signers, writable keys, then readonly keys.

import { fromBase58 } from "@sdp/intents-client/encoding";

export interface AccountMeta {
  address: string;
  signer: boolean;
  writable: boolean;
}

export interface Instruction {
  program: string;
  accounts: AccountMeta[];
  data: Uint8Array;
}

/// A compact-u16: seven bits per byte, low bits first, with the high bit set on each byte but the last.
function compactU16(value: number): number[] {
  const low = value & 0x7f;
  return value < 0x80 ? [low] : [low | 0x80, ...compactU16(value >> 7)];
}

/// Every key once, with the strongest role any instruction gives it, in first-seen order.
function keysOf(payer: string, instructions: Instruction[]): AccountMeta[] {
  const metas = [
    { address: payer, signer: true, writable: true },
    ...instructions.flatMap((instruction) => [
      ...instruction.accounts,
      { address: instruction.program, signer: false, writable: false },
    ]),
  ];
  const merged = new Map<string, AccountMeta>();

  for (const meta of metas) {
    const seen = merged.get(meta.address);
    merged.set(meta.address, {
      address: meta.address,
      signer: meta.signer || (seen?.signer ?? false),
      writable: meta.writable || (seen?.writable ?? false),
    });
  }

  const keys = [...merged.values()];
  const group = (signer: boolean, writable: boolean) =>
    keys.filter((key) => key.signer === signer && key.writable === writable);

  return [
    ...group(true, true),
    ...group(true, false),
    ...group(false, true),
    ...group(false, false),
  ];
}

export function legacyMessage(
  payer: string,
  instructions: Instruction[],
  blockhash: string
): Uint8Array {
  const keys = keysOf(payer, instructions);
  const indexOf = (address: string) => keys.findIndex((key) => key.address === address);
  const count = (test: (key: AccountMeta) => boolean) => keys.filter(test).length;
  const compiled = instructions.flatMap((instruction) => [
    indexOf(instruction.program),
    ...compactU16(instruction.accounts.length),
    ...instruction.accounts.map((account) => indexOf(account.address)),
    ...compactU16(instruction.data.length),
    ...instruction.data,
  ]);

  return Uint8Array.from([
    count((key) => key.signer),
    count((key) => key.signer && !key.writable),
    count((key) => !key.signer && !key.writable),
    ...compactU16(keys.length),
    ...keys.flatMap((key) => [...fromBase58(key.address)]),
    ...fromBase58(blockhash),
    ...compactU16(instructions.length),
    ...compiled,
  ]);
}
