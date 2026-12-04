// A SOL transfer from the fee payer, which the page builds itself: one System program transfer in a
// legacy message. It moves the fee payer's spare SOL into the vault.

import { u32le, u64le } from "@/devnet/bytes";
import type { FeePayer } from "@/devnet/fee-payer";
import { type Instruction, legacyMessage } from "@/devnet/legacy-message";
import { confirm, latestBlockhash, sendTransaction } from "@/devnet/rpc";
import { SYSTEM_PROGRAM } from "@/tokens";

/// The System program's `Transfer` index.
const TRANSFER = 2;

function transfer(from: string, to: string, lamports: bigint): Instruction {
  return {
    program: SYSTEM_PROGRAM,
    accounts: [
      { address: from, signer: true, writable: true },
      { address: to, signer: false, writable: true },
    ],
    data: Uint8Array.from([...u32le(TRANSFER), ...u64le(lamports)]),
  };
}

export async function transferSol(payer: FeePayer, to: string, lamports: bigint): Promise<string> {
  const instruction = transfer(payer.address, to, lamports);
  const message = legacyMessage(payer.address, [instruction], await latestBlockhash());
  const signature = await payer.sign(message);
  const sent = await sendTransaction(Uint8Array.from([1, ...signature, ...message]));
  await confirm(sent);

  return sent;
}
