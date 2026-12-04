// Squads v4's addresses, as `intents/crates/squads` derives them. The page derives each one itself,
// so a service cannot name another account as the multisig's.

import { fromBase58 } from "@sdp/intents-client/encoding";

import { programAddress } from "@/devnet/verifier";

// biome-ignore lint/security/noSecrets: a public program id.
export const SQUADS_PROGRAM = "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf";

/// A member who can initiate, vote and execute.
export const ALL_PERMISSIONS = 0b111;
export const VOTE_PERMISSION = 0b010;
export const EXECUTE_PERMISSION = 0b100;

const utf8 = (text: string) => new TextEncoder().encode(text);

function u64le(value: bigint): Uint8Array {
  const bytes = new Uint8Array(8);
  new DataView(bytes.buffer).setBigUint64(0, value, true);
  return bytes;
}

const squads = (...seeds: Uint8Array[]) => programAddress(SQUADS_PROGRAM, seeds);

export function programConfigAddress(): Promise<string> {
  return squads(utf8("multisig"), utf8("program_config"));
}

export function multisigAddress(createKey: string): Promise<string> {
  return squads(utf8("multisig"), utf8("multisig"), fromBase58(createKey));
}

export function vaultAddress(multisig: string): Promise<string> {
  return squads(utf8("multisig"), fromBase58(multisig), utf8("vault"), Uint8Array.of(0));
}

export function transactionAddress(multisig: string, index: bigint): Promise<string> {
  return squads(utf8("multisig"), fromBase58(multisig), utf8("transaction"), u64le(index));
}

export function proposalAddress(multisig: string, index: bigint): Promise<string> {
  return squads(
    utf8("multisig"),
    fromBase58(multisig),
    utf8("transaction"),
    u64le(index),
    utf8("proposal")
  );
}
