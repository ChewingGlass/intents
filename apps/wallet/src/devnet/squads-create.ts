// A new Squads v4 multisig, which the page's fee payer creates with `multisig_create_v2`. No
// interface creates a multisig, so the page builds the instruction itself. A fresh key seeds the
// multisig's address and signs once. The multisig has no config authority and no time lock, so
// only its members change it, through proposals.

import { signedTransaction } from "@sdp/intents-client/browser-wallet";
import { fromBase58 } from "@sdp/intents-client/encoding";
import { z } from "zod";

import { fail } from "@/devnet/errors";
import type { FeePayer } from "@/devnet/fee-payer";
import { type Instruction, legacyMessage } from "@/devnet/legacy-message";
import { newKey } from "@/devnet/new-key";
import { AccountData, confirm, rpc, sendTransaction } from "@/devnet/rpc";
import {
  ALL_PERMISSIONS,
  multisigAddress,
  programConfigAddress,
  SQUADS_PROGRAM,
} from "@/devnet/squads";
import { decodeTreasury, kindOf } from "@/devnet/squads-accounts";

/// `sha256("global:multisig_create_v2")[..8]`.
const CREATE_V2 = [0x32, 0xdd, 0xc7, 0x5d, 0x28, 0xf5, 0x8b, 0xe9];
const SYSTEM_PROGRAM = "11111111111111111111111111111111";

const Blockhash = z.object({ value: z.object({ blockhash: z.string() }) });

function littleEndian(value: number, bytes: 2 | 4): number[] {
  return Array.from({ length: bytes }, (_, index) => (value >> (8 * index)) & 0xff);
}

/// `MultisigCreateArgsV2` in borsh: no config authority, the threshold, each member with every
/// permission, no time lock, no rent collector and no memo.
function createArgs(members: readonly string[], threshold: number): Uint8Array {
  return Uint8Array.from([
    ...CREATE_V2,
    0,
    ...littleEndian(threshold, 2),
    ...littleEndian(members.length, 4),
    ...members.flatMap((member) => [...fromBase58(member), ALL_PERMISSIONS]),
    ...littleEndian(0, 4),
    0,
    0,
  ]);
}

/// The program config's treasury, which takes the creation fee. Devnet's fee is zero.
async function treasury(config: string): Promise<string> {
  const { value } = await rpc(
    "getMultipleAccounts",
    [[config], { encoding: "base64", commitment: "confirmed" }],
    z.object({ value: z.tuple([AccountData]) })
  );
  const [account] = value;
  if (kindOf(account) !== "programConfig" || account === null)
    return fail({ kind: "notOnDevnet", reason: "Devnet has no Squads v4 program config." });

  return decodeTreasury(account);
}

export interface CreatedMultisig {
  address: string;
  signature: string;
}

/// The fee payer pays the multisig's rent and signs as its creator, and is not a member.
export async function createMultisig(
  payer: FeePayer,
  members: readonly string[],
  threshold: number
): Promise<CreatedMultisig> {
  const createKey = await newKey();
  const config = await programConfigAddress();
  const [address, feeTreasury, latest] = await Promise.all([
    multisigAddress(createKey.address),
    treasury(config),
    rpc("getLatestBlockhash", [{ commitment: "confirmed" }], Blockhash),
  ]);
  const create: Instruction = {
    program: SQUADS_PROGRAM,
    accounts: [
      { address: config, signer: false, writable: false },
      { address: feeTreasury, signer: false, writable: true },
      { address, signer: false, writable: true },
      { address: createKey.address, signer: true, writable: false },
      { address: payer.address, signer: true, writable: true },
      { address: SYSTEM_PROGRAM, signer: false, writable: false },
    ],
    data: createArgs(members, threshold),
  };
  const message = legacyMessage(payer.address, [create], latest.value.blockhash);
  const signatures = await Promise.all(
    [payer, createKey].map(async (key) => ({
      address: key.address,
      signature: await key.sign(message),
    }))
  );
  const wire = signedTransaction(message, signatures);
  if (wire === null)
    return fail({ kind: "wallet", reason: "the create message needs another signer" });

  const signature = await sendTransaction(wire);
  await confirm(signature);

  return { address, signature };
}
