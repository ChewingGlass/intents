// Transactions that the owner's wallet signs and pays for itself, with instructions that the page
// builds: a System transfer, and the bunker's `open`.

import { toBase64 } from "@sdp/intents-client/encoding";
import { u32le, u64le } from "@/devnet/bytes";
import type { CreateKey } from "@/devnet/create-key";
import { sendingMessage } from "@/devnet/errors";
import { type Instruction, legacyMessage } from "@/devnet/legacy-message";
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

/// A transaction of `instructions` that the owner signs, and the create key of an `open` signs as
/// its only other signer. The wallet asks the person first, and the page sends the transaction that
/// it signed. Returns the signature once it is confirmed.
export async function sendFromWallet(
  owner: OwnerSigner,
  instructions: Instruction[],
  createKey: CreateKey | null = null
): Promise<string> {
  if (owner.signOwnTransaction === null)
    throw new Error(`${owner.wallet.name} signs no transactions`);

  const message = legacyMessage(owner.address, instructions, await latestBlockhash());
  const createKeySignature = createKey === null ? [] : [...(await createKey.sign(message))];
  const unsigned = Uint8Array.from([
    createKey === null ? 1 : 2,
    ...new Uint8Array(64),
    ...createKeySignature,
    ...message,
  ]);
  const { signOwnTransaction } = owner;

  return sendingMessage(toBase64(message), async () => {
    const sent = await sendTransaction(await signOwnTransaction(unsigned));
    await confirm(sent);

    return sent;
  });
}
