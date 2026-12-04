// A SOL transfer from the fee payer, which the page builds itself: one System program transfer in a
// legacy message. It moves the fee payer's spare SOL into the vault.

import { fromBase58 } from "@sdp/intents-client/encoding";
import { z } from "zod";

import type { FeePayer } from "@/devnet/fee-payer";
import { confirm, rpc, sendTransaction } from "@/devnet/rpc";

const SYSTEM_PROGRAM = new Uint8Array(32);
const TRANSFER = 2;

function u32(value: number): Uint8Array {
  const bytes = new Uint8Array(4);
  new DataView(bytes.buffer).setUint32(0, value, true);
  return bytes;
}

function u64(value: bigint): Uint8Array {
  const bytes = new Uint8Array(8);
  new DataView(bytes.buffer).setBigUint64(0, value, true);
  return bytes;
}

/// allow-verbose: the bytes are the legacy message format, which the runtime reads field by field.
/// Header: one signer, no readonly signer, one readonly unsigned key (the System program). Keys:
/// payer, recipient, System program. One instruction: program 2, accounts 0 and 1, and the data
/// `u32 2` (transfer) then `u64 lamports`. Every length here is below 128, so each compact-u16
/// length is one byte.
function transferMessage(
  from: string,
  to: string,
  lamports: bigint,
  blockhash: string
): Uint8Array {
  const data = [...u32(TRANSFER), ...u64(lamports)];

  // biome-ignore format: the rows follow the message's fields.
  return Uint8Array.from([
    1, 0, 1,
    3, ...fromBase58(from), ...fromBase58(to), ...SYSTEM_PROGRAM,
    ...fromBase58(blockhash),
    1, 2, 2, 0, 1, data.length, ...data,
  ]);
}

const Blockhash = z.object({ value: z.object({ blockhash: z.string() }) });

export async function transferSol(payer: FeePayer, to: string, lamports: bigint): Promise<string> {
  const { value } = await rpc("getLatestBlockhash", [{ commitment: "confirmed" }], Blockhash);
  const message = transferMessage(payer.address, to, lamports, value.blockhash);
  const signature = await payer.sign(message);
  const sent = await sendTransaction(Uint8Array.from([1, ...signature, ...message]));
  await confirm(sent);

  return sent;
}
