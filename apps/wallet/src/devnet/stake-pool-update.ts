// The epoch update of an SPL stake pool, which nobody runs on devnet. The program refuses a deposit
// into a pool that is behind the current epoch. Anyone can update a pool, so the page's fee payer
// pays and signs. The update moves nothing out of the vault and is not in the owner's signed text.
// Layouts follow `instruction.rs` and `state.rs` in github.com/solana-program/stake-pool.

import { signedTransaction } from "@sdp/intents-client/browser-wallet";
import { base58, fromBase58, fromBase64 } from "@sdp/intents-client/encoding";
import { z } from "zod";

import { fail } from "@/devnet/errors";
import type { FeePayer } from "@/devnet/fee-payer";
import { type Instruction, legacyMessage } from "@/devnet/legacy-message";
import { AccountData, confirm, rpc, sendTransaction } from "@/devnet/rpc";
import { programAddress } from "@/devnet/verifier";

// biome-ignore lint/security/noSecrets: the SPL stake pool program's public address.
const STAKE_POOL_PROGRAM = "SPoo1Ku8WFXoNDMHPsrGSTSG1Y47rzgn41SLUNakuHy";
const STAKE_PROGRAM = "Stake11111111111111111111111111111111111111";
const CLOCK_SYSVAR = "SysvarC1ock11111111111111111111111111111111";
const STAKE_HISTORY_SYSVAR = "SysvarStakeHistory1111111111111111111111111";

/// Indexes in `StakePoolInstruction`.
const UPDATE_VALIDATOR_LIST_BALANCE = 6;
const UPDATE_STAKE_POOL_BALANCE = 7;
const CLEANUP_REMOVED_VALIDATOR_ENTRIES = 8;

/// `MAX_VALIDATORS_TO_UPDATE`, which the program's compute budget sets.
const VALIDATORS_PER_UPDATE = 4;

/// `AccountType` values.
const STAKE_POOL_ACCOUNT = 1;
const VALIDATOR_LIST_ACCOUNT = 2;

/// Field offsets in `StakePool`.
const VALIDATOR_LIST_OFFSET = 98;
const RESERVE_OFFSET = 130;
const POOL_MINT_OFFSET = 162;
const MANAGER_FEE_OFFSET = 194;
const TOKEN_PROGRAM_OFFSET = 226;
const LAST_UPDATE_EPOCH_OFFSET = 274;

/// `ValidatorListHeader` is the account type and `max_validators`. A u32 count of
/// `ValidatorStakeInfo` entries follows it.
const VALIDATOR_COUNT_OFFSET = 5;
const VALIDATORS_OFFSET = 9;
const VALIDATOR_LENGTH = 73;
const ENTRY_LAST_UPDATE_EPOCH = 16;
const ENTRY_TRANSIENT_SEED = 24;
const ENTRY_VALIDATOR_SEED = 36;
const ENTRY_VOTE = 41;

const ADDRESS_LENGTH = 32;
const utf8 = new TextEncoder();

interface StakePool {
  address: string;
  validatorList: string;
  reserve: string;
  poolMint: string;
  managerFeeAccount: string;
  tokenProgram: string;
  lastUpdateEpoch: bigint;
}

interface ValidatorEntry {
  vote: Uint8Array;
  lastUpdateEpoch: bigint;
  validatorSeed: number;
  transientSeed: bigint;
}

/// The validators of one `UpdateValidatorListBalance`, from `startIndex` in the list.
interface ValidatorChunk {
  startIndex: number;
  validators: ValidatorEntry[];
}

interface StakeAccounts {
  validator: string;
  transient: string;
}

interface DataSlice {
  offset: number;
  length: number;
}

const Blockhash = z.object({ value: z.object({ blockhash: z.string() }) });
const EpochInfo = z.object({ epoch: z.number().int().nonnegative() });

function view(bytes: Uint8Array): DataView {
  return new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

function u32le(value: number): Uint8Array {
  const bytes = new Uint8Array(4);
  view(bytes).setUint32(0, value, true);

  return bytes;
}

function u64le(value: bigint): Uint8Array {
  const bytes = new Uint8Array(8);
  view(bytes).setBigUint64(0, value, true);

  return bytes;
}

function addressAt(bytes: Uint8Array, offset: number): string {
  return base58(bytes.subarray(offset, offset + ADDRESS_LENGTH));
}

/// The data of an account that the stake pool program owns, or the part of it in `slice`.
async function programData(address: string, slice: DataSlice | null): Promise<Uint8Array> {
  const dataSlice = slice === null ? {} : { dataSlice: slice };
  const { value } = await rpc(
    "getAccountInfo",
    [address, { encoding: "base64", commitment: "confirmed", ...dataSlice }],
    z.object({ value: AccountData })
  );
  if (value?.owner !== STAKE_POOL_PROGRAM)
    return fail({ kind: "notOnDevnet", reason: `${address} is not an SPL stake pool account` });

  return fromBase64(value.data[0]);
}

async function readStakePool(address: string): Promise<StakePool> {
  const bytes = await programData(address, null);
  if (bytes[0] !== STAKE_POOL_ACCOUNT || bytes.length < LAST_UPDATE_EPOCH_OFFSET + 8)
    return fail({ kind: "notOnDevnet", reason: `${address} is not an SPL stake pool` });

  return {
    address,
    validatorList: addressAt(bytes, VALIDATOR_LIST_OFFSET),
    reserve: addressAt(bytes, RESERVE_OFFSET),
    poolMint: addressAt(bytes, POOL_MINT_OFFSET),
    managerFeeAccount: addressAt(bytes, MANAGER_FEE_OFFSET),
    tokenProgram: addressAt(bytes, TOKEN_PROGRAM_OFFSET),
    lastUpdateEpoch: view(bytes).getBigUint64(LAST_UPDATE_EPOCH_OFFSET, true),
  };
}

function decodeValidator(bytes: Uint8Array): ValidatorEntry {
  const fields = view(bytes);

  return {
    vote: bytes.slice(ENTRY_VOTE, ENTRY_VOTE + ADDRESS_LENGTH),
    lastUpdateEpoch: fields.getBigUint64(ENTRY_LAST_UPDATE_EPOCH, true),
    validatorSeed: fields.getUint32(ENTRY_VALIDATOR_SEED, true),
    transientSeed: fields.getBigUint64(ENTRY_TRANSIENT_SEED, true),
  };
}

/// The list holds room for every validator the pool allows, so the page reads only the entries in
/// use.
async function readValidators(list: string): Promise<ValidatorEntry[]> {
  const header = await programData(list, { offset: 0, length: VALIDATORS_OFFSET });
  if (header[0] !== VALIDATOR_LIST_ACCOUNT || header.length !== VALIDATORS_OFFSET)
    return fail({ kind: "notOnDevnet", reason: `${list} is not an SPL validator list` });

  const count = view(header).getUint32(VALIDATOR_COUNT_OFFSET, true);
  if (count === 0) return [];

  const length = count * VALIDATOR_LENGTH;
  const entries = await programData(list, { offset: VALIDATORS_OFFSET, length });
  if (entries.length !== length)
    return fail({ kind: "notOnDevnet", reason: `${list} holds fewer validators than it counts` });

  return Array.from({ length: count }, (_, index) =>
    decodeValidator(entries.subarray(index * VALIDATOR_LENGTH, (index + 1) * VALIDATOR_LENGTH))
  );
}

/// The chunks that hold a validator not yet updated in `epoch`.
function staleChunks(validators: ValidatorEntry[], epoch: bigint): ValidatorChunk[] {
  const chunks = Array.from(
    { length: Math.ceil(validators.length / VALIDATORS_PER_UPDATE) },
    (_, index) => index * VALIDATORS_PER_UPDATE
  ).map((startIndex) => ({
    startIndex,
    validators: validators.slice(startIndex, startIndex + VALIDATORS_PER_UPDATE),
  }));

  return chunks.filter((chunk) => chunk.validators.some((entry) => entry.lastUpdateEpoch < epoch));
}

/// `find_stake_program_address`, where a seed of zero adds no seed, and
/// `find_transient_stake_program_address`.
async function stakeAccountsOf(pool: string, entry: ValidatorEntry): Promise<StakeAccounts> {
  const poolBytes = fromBase58(pool);
  const validatorSeed = entry.validatorSeed === 0 ? [] : [u32le(entry.validatorSeed)];
  const transientSeeds = [
    utf8.encode("transient"),
    entry.vote,
    poolBytes,
    u64le(entry.transientSeed),
  ];
  const [validator, transient] = await Promise.all([
    programAddress(STAKE_POOL_PROGRAM, [entry.vote, poolBytes, ...validatorSeed]),
    programAddress(STAKE_POOL_PROGRAM, transientSeeds),
  ]);

  return { validator, transient };
}

/// `UpdateValidatorListBalance` with `no_merge` false.
async function listUpdate(
  pool: StakePool,
  withdrawAuthority: string,
  chunk: ValidatorChunk
): Promise<Instruction> {
  const stakeAccounts = await Promise.all(
    chunk.validators.map((entry) => stakeAccountsOf(pool.address, entry))
  );

  return {
    program: STAKE_POOL_PROGRAM,
    accounts: [
      { address: pool.address, signer: false, writable: false },
      { address: withdrawAuthority, signer: false, writable: false },
      { address: pool.validatorList, signer: false, writable: true },
      { address: pool.reserve, signer: false, writable: true },
      { address: CLOCK_SYSVAR, signer: false, writable: false },
      { address: STAKE_HISTORY_SYSVAR, signer: false, writable: false },
      { address: STAKE_PROGRAM, signer: false, writable: false },
      ...stakeAccounts.flatMap((accounts) => [
        { address: accounts.validator, signer: false, writable: true },
        { address: accounts.transient, signer: false, writable: true },
      ]),
    ],
    data: Uint8Array.from([UPDATE_VALIDATOR_LIST_BALANCE, ...u32le(chunk.startIndex), 0]),
  };
}

function poolBalanceUpdate(pool: StakePool, withdrawAuthority: string): Instruction {
  return {
    program: STAKE_POOL_PROGRAM,
    accounts: [
      { address: pool.address, signer: false, writable: true },
      { address: withdrawAuthority, signer: false, writable: false },
      { address: pool.validatorList, signer: false, writable: true },
      { address: pool.reserve, signer: false, writable: false },
      { address: pool.managerFeeAccount, signer: false, writable: true },
      { address: pool.poolMint, signer: false, writable: true },
      { address: pool.tokenProgram, signer: false, writable: false },
    ],
    data: Uint8Array.from([UPDATE_STAKE_POOL_BALANCE]),
  };
}

function cleanupRemovedValidators(pool: StakePool): Instruction {
  return {
    program: STAKE_POOL_PROGRAM,
    accounts: [
      { address: pool.address, signer: false, writable: true },
      { address: pool.validatorList, signer: false, writable: true },
    ],
    data: Uint8Array.from([CLEANUP_REMOVED_VALIDATOR_ENTRIES]),
  };
}

/// Sends one transaction for each group in parallel, and waits until all of them confirm.
async function sendAll(payer: FeePayer, groups: Instruction[][]): Promise<void> {
  const latest = await rpc("getLatestBlockhash", [{ commitment: "confirmed" }], Blockhash);

  const signatures = await Promise.all(
    groups.map(async (instructions) => {
      const message = legacyMessage(payer.address, instructions, latest.value.blockhash);
      const signature = await payer.sign(message);
      const wire = signedTransaction(message, [{ address: payer.address, signature }]);
      if (wire === null)
        return fail({ kind: "wallet", reason: "the stake pool update needs another signer" });

      return sendTransaction(wire);
    })
  );

  await Promise.all(signatures.map(confirm));
}

async function update(address: string, payer: FeePayer): Promise<void> {
  const [pool, epochInfo] = await Promise.all([
    readStakePool(address),
    rpc("getEpochInfo", [{ commitment: "confirmed" }], EpochInfo),
  ]);

  const epoch = BigInt(epochInfo.epoch);
  if (pool.lastUpdateEpoch >= epoch) return;

  const [validators, withdrawAuthority] = await Promise.all([
    readValidators(pool.validatorList),
    programAddress(STAKE_POOL_PROGRAM, [fromBase58(address), utf8.encode("withdraw")]),
  ]);

  const listUpdates = await Promise.all(
    staleChunks(validators, epoch).map((chunk) => listUpdate(pool, withdrawAuthority, chunk))
  );

  // The balance update fails until every validator in the list holds this epoch's balance.
  await sendAll(
    payer,
    listUpdates.map((instruction) => [instruction])
  );

  await sendAll(payer, [
    [poolBalanceUpdate(pool, withdrawAuthority), cleanupRemovedValidators(pool)],
  ]);
}

const updating = new Map<string, Promise<void>>();

/// Brings `pool` up to the current epoch when it is behind. A second call while one runs waits for
/// the first.
export function updateStakePoolIfStale(pool: string, payer: FeePayer): Promise<void> {
  const running = updating.get(pool) ?? update(pool, payer).finally(() => updating.delete(pool));
  updating.set(pool, running);

  return running;
}
