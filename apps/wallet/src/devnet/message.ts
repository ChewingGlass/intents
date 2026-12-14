// A v1 message of instructions that the page builds itself, for an account that no intent
// creates yet. A v1 message holds no ComputeBudget instructions, so the config sets the limits.

import {
  AccountRole,
  address,
  appendTransactionMessageInstructions,
  blockhash,
  compileTransactionMessage,
  createTransactionMessage,
  getCompiledTransactionMessageEncoder,
  pipe,
  setTransactionMessageComputeUnitLimit,
  setTransactionMessageFeePayer,
  setTransactionMessageLifetimeUsingBlockhash,
  setTransactionMessageLoadedAccountsDataSizeLimit,
} from "@solana/kit";

/// A v1 message sets both limits, because an unset limit is zero and the transaction then fails.
const COMPUTE_UNIT_LIMIT = 1_400_000;
const LOADED_ACCOUNTS_DATA_SIZE_LIMIT = 64 * 1024 * 1024;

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

function roleOf({ signer, writable }: AccountMeta): AccountRole {
  if (signer) return writable ? AccountRole.WRITABLE_SIGNER : AccountRole.READONLY_SIGNER;

  return writable ? AccountRole.WRITABLE : AccountRole.READONLY;
}

export function v1Message(
  payer: string,
  instructions: Instruction[],
  latestBlockhash: string
): Uint8Array {
  const message = pipe(
    createTransactionMessage({ version: 1 }),
    (empty) => setTransactionMessageFeePayer(address(payer), empty),
    (open) =>
      setTransactionMessageLifetimeUsingBlockhash(
        { blockhash: blockhash(latestBlockhash), lastValidBlockHeight: 0n },
        open
      ),
    (open) =>
      appendTransactionMessageInstructions(
        instructions.map((instruction) => ({
          programAddress: address(instruction.program),
          accounts: instruction.accounts.map((account) => ({
            address: address(account.address),
            role: roleOf(account),
          })),
          data: instruction.data,
        })),
        open
      ),
    (open) => setTransactionMessageComputeUnitLimit(COMPUTE_UNIT_LIMIT, open),
    (open) =>
      setTransactionMessageLoadedAccountsDataSizeLimit(LOADED_ACCOUNTS_DATA_SIZE_LIMIT, open)
  );

  return Uint8Array.from(
    getCompiledTransactionMessageEncoder().encode(compileTransactionMessage(message))
  );
}
