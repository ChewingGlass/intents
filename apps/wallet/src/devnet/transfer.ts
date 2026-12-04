// A SOL transfer that the page builds itself: one System program transfer in a legacy message. The
// fee payer moves its spare SOL into the vault, and the owner's wallet can fund the fee payer.

import { u32le, u64le } from "@/devnet/bytes";
import type { FeePayer } from "@/devnet/fee-payer";
import { type Instruction, legacyMessage } from "@/devnet/legacy-message";
import type { Owner } from "@/devnet/owner";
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
  const message = legacyMessage(
    payer.address,
    [transfer(payer.address, to, lamports)],
    await latestBlockhash()
  );

  return sendSigned(message, await payer.sign(message));
}

/// A transfer from the owner's wallet, which pays its own fee. The wallet asks the person first,
/// and the page sends the transaction that it signed.
export async function transferFromWallet(
  owner: Owner,
  to: string,
  lamports: bigint
): Promise<string> {
  if (owner.signOwnTransaction === null)
    throw new Error(`${owner.wallet.name} signs no transactions`);

  const from = owner.account.address;
  const message = legacyMessage(from, [transfer(from, to, lamports)], await latestBlockhash());
  const unsigned = Uint8Array.from([1, ...new Uint8Array(64), ...message]);

  return sendWire(await owner.signOwnTransaction(unsigned));
}

function sendSigned(message: Uint8Array, signature: Uint8Array): Promise<string> {
  return sendWire(Uint8Array.from([1, ...signature, ...message]));
}

async function sendWire(wire: Uint8Array): Promise<string> {
  const sent = await sendTransaction(wire);
  await confirm(sent);

  return sent;
}
