// Transactions that the owner's wallet signs and pays for itself: a System transfer, and the
// transactions that the service compiles to open a Vector account or a scope.

import { fromBase64, toBase64 } from "@sdp/intents-client/encoding";
import { unsignedTransaction } from "@sdp/intents-client/transaction-layout";
import { u32le, u64le } from "@/devnet/bytes";
import { sendingMessage } from "@/devnet/errors";
import { type Instruction, v1Message } from "@/devnet/message";
import type { OwnerSigner } from "@/devnet/owner";
import { confirm, latestBlockhash, sendTransaction } from "@/devnet/rpc";
import { SYSTEM_PROGRAM } from "@/tokens";

/// The System program's `Transfer` index.
const TRANSFER = 2;

export function transfer(from: string, to: string, lamports: bigint): Instruction {
  return {
    program: SYSTEM_PROGRAM,
    accounts: [
      { address: from, signer: true, writable: true },
      { address: to, signer: false, writable: true },
    ],
    data: Uint8Array.from([...u32le(TRANSFER), ...u64le(lamports)]),
  };
}

/// Has the owner's wallet sign `message`, which only the owner signs, and sends it. Returns the
/// signature once it is confirmed.
export async function sendMessageFromWallet(
  owner: OwnerSigner,
  message: Uint8Array
): Promise<string> {
  const { signOwnTransaction } = owner;
  if (signOwnTransaction === null) throw new Error(`${owner.wallet.name} signs no transactions`);

  return sendingMessage(toBase64(message), async () => {
    const sent = await sendTransaction(await signOwnTransaction(unsignedTransaction(message, [])));
    await confirm(sent);

    return sent;
  });
}

/// The same for a message that the service compiled, in base64.
export function sendCompiledFromWallet(owner: OwnerSigner, messageBytes: string): Promise<string> {
  return sendMessageFromWallet(owner, fromBase64(messageBytes));
}

/// A transaction of `instructions` that the owner signs and pays for.
export async function sendFromWallet(
  owner: OwnerSigner,
  instructions: Instruction[]
): Promise<string> {
  return sendMessageFromWallet(
    owner,
    v1Message(owner.address, instructions, await latestBlockhash())
  );
}
