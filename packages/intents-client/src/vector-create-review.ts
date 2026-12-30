// The page's review of the transactions that create a Vector wallet. The service builds them and
// the owner's wallet signs them, so the page builds the transactions it expects from values it
// knows, and it refuses any difference.

import type { Verifier } from "@intents/verifier";
import { concat, equal, u16le, u64le } from "#/bytes";
import { base58, fromBase58, fromBase64 } from "#/encoding";
import type { PageAccount } from "#/page-account";
import { type DecodedInstruction, type DecodedV1Message, decodeV1Message } from "#/v1-message";

export interface VectorPrograms {
  vector: string;
  registry: string;
  ed25519Verifier: string;
  mlDsa44Verifier: string;
}

// biome-ignore lint/security/noSecrets: a public program id.
const DEVNET_VECTOR = "AoigpuRz2TBSP2jPUPTWvxsdY9i5DMqM1GhB3vyrSWPU";
// biome-ignore lint/security/noSecrets: a public program id.
const DEVNET_REGISTRY = "RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky";
// biome-ignore lint/security/noSecrets: a public program id.
const ED25519_VERIFIER = "3ugByV8AwyDqogygjeoizisxANiNqexbnws2zBzSjjUM";
// biome-ignore lint/security/noSecrets: a public program id.
const ML_DSA_44_VERIFIER = "AQyBAuaRS9XeuedCB4Eqj7ZJVij3sM58RFwow5boKUTa";

export const DEVNET_VECTOR_PROGRAMS: VectorPrograms = {
  vector: DEVNET_VECTOR,
  registry: DEVNET_REGISTRY,
  ed25519Verifier: ED25519_VERIFIER,
  mlDsa44Verifier: ML_DSA_44_VERIFIER,
};

// biome-ignore lint/security/noSecrets: a public program id.
export const SCOPE_GUARD_PROGRAM = "3tjNFiqSj6MxhKw7vPn8hxkj6z5y4R2VvrfTNpMi42Tm";

/// The programs of a cluster, or `null` for a chain that the page has no constants for.
export function vectorProgramsOf(chain: string): VectorPrograms | null {
  return chain === "solana:devnet" || chain === "devnet" ? DEVNET_VECTOR_PROGRAMS : null;
}

/// The owner key as the create route names it: a base58 Ed25519 key, or the base64 ML-DSA-44 public key.
export type CreateOwner =
  | { scheme: "ed25519"; key: string }
  | { scheme: "mlDsa44"; publicKey: string };

/// The guard program and config that a scope account names. Any authority of a scope can name any
/// program, so a registration takes a `KnownGuard`.
export interface GuardTarget {
  program: string;
  config: string;
}

/// A guard whose program the page trusts with the payer's signature. The payer signs a
/// registration, so another program could spend from the payer.
export class KnownGuard implements GuardTarget {
  readonly program: string;
  readonly config: string;
  declare protected readonly checked: true;

  private constructor({ program, config }: GuardTarget) {
    this.program = program;
    this.config = config;
  }

  static of(target: GuardTarget): KnownGuard {
    if (target.program !== SCOPE_GUARD_PROGRAM) {
      throw new VectorCreateRefused(`the scope names the unknown guard program ${target.program}`);
    }

    return new KnownGuard(target);
  }
}

/// A shared scope that a new wallet follows, with every guard that the scope account names.
export interface FollowedScope {
  address: string;
  guards: readonly KnownGuard[];
}

export interface VectorCreateRequest {
  programs: VectorPrograms;
  owner: CreateOwner;
  /// The shared scope that the wallet's first text follows, or `null`.
  follows: FollowedScope | null;
  index: number;
  payer: string;
  /// The lamports that the page asked the create to send to the system wallet, or `null` for none.
  fundLamports: bigint | null;
  /// The base64 v1 messages of the service's answer, in the order that they land.
  messages: readonly string[];
}

export interface ReviewedVectorCreate {
  wallet: string;
  systemWallet: string;
  scope: string;
}

/// The part of `Verifier` that the review uses.
export type AddressDeriver = Pick<Verifier, "programAddress">;

export class VectorCreateRefused extends Error {
  readonly reason: string;

  constructor(reason: string) {
    super(`The service's create transaction is refused: ${reason}`);
    this.name = "VectorCreateRefused";
    this.reason = reason;
  }
}

export const SYSTEM_PROGRAM = "11111111111111111111111111111111";
const ED25519_KEY_BYTES = 32;
const ML_DSA_44_KEY_BYTES = 1_312;
const IDENTITY_TAIL_BYTES = 35;
const GUARD_COUNTER_SEED = "breaker";
const OWN_TAG = 0;
const SHARED_TAG = 1;
export const INITIALIZE = 2;
const SYSTEM_TRANSFER = [2, 0, 0, 0];
const MAX_COMPUTE_UNITS = 1_400_000;
const MAX_LOADED_ACCOUNTS_DATA_BYTES = 64 * 1024 * 1024;
const MAX_HEAP_BYTES = 256 * 1024;

/// Where Vector's `Initialize` stops growing an account: the header, one instruction's growth, and
/// the bytes that the ML-DSA-44 verifier appends to the identity (padding and the prepared key).
const VECTOR_KEY_OFFSET = 112;
const MAX_ACCOUNT_GROWTH = 10_240;
const EXPAND_BYTES = 1_024;
const ML_DSA_44_ADDED_BYTES = 2 + 20_544;

/// Derives the wallet from the owner key, the scope and the index, then compares each message of
/// the create with the transaction that the page expects. Throws `VectorCreateRefused` on any
/// difference. The result holds the addresses that the page derived itself.
export async function reviewVectorCreate(
  deriver: AddressDeriver,
  request: VectorCreateRequest
): Promise<ReviewedVectorCreate> {
  const { programs, payer } = request;
  const { wallet, systemWallet, owner, tail } = await deriveVectorWallet(
    deriver,
    programs,
    request.owner,
    { kind: "own" },
    request.index
  );
  const ownScope = await ownScopeOf(deriver, programs.registry, payer, systemWallet);

  const first = [
    ownScope.creation,
    ...(request.follows === null
      ? []
      : guardRegistrations(deriver, request.follows, payer, systemWallet)),
    ...(request.fundLamports === null || request.fundLamports === 0n
      ? []
      : [systemTransfer(payer, systemWallet, request.fundLamports)]),
  ];
  const initialize = vectorInstruction(programs, owner.verifier, payer, wallet, [
    INITIALIZE,
    ...owner.key,
    ...tail,
  ]);
  const expand = vectorInstruction(programs, owner.verifier, payer, wallet, [INITIALIZE]);
  const expected = [
    [...first, initialize],
    ...Array.from({ length: expandCount(owner) }, () => [expand]),
  ];
  if (request.messages.length !== expected.length) {
    throw new VectorCreateRefused(
      `it holds ${request.messages.length} messages, and the page expects ${expected.length}`
    );
  }

  expected.forEach((instructions, position) => {
    const message = request.messages[position];
    if (message === undefined) throw new VectorCreateRefused("a message is missing");

    reviewMessage(position, message, payer, instructions);
  });

  return { wallet, systemWallet, scope: ownScope.address };
}

export interface OwnerKey {
  key: Uint8Array;
  verifier: string;
}

/// The scope that a wallet's identity names.
export type ScopeName = { kind: "own" } | { kind: "shared"; address: string };

export interface DerivedVectorWallet {
  wallet: string;
  systemWallet: string;
  owner: OwnerKey;
  tail: Uint8Array;
}

/// The Vector account and its system wallet, as the service derives them: the seed is the SHA-256 of
/// the verifier program, the whole owner key and the identity tail. Every page derivation uses this
/// function, so the review and the discovery cannot differ.
export async function deriveVectorWallet(
  deriver: AddressDeriver,
  programs: VectorPrograms,
  ownerRequest: CreateOwner,
  scope: ScopeName,
  index: number
): Promise<DerivedVectorWallet> {
  const owner = ownerKey(programs, ownerRequest);
  const tail = identityTail(scope, index);
  const seed = await sha256(concat([fromBase58(owner.verifier), owner.key, tail]));
  const wallet = deriver.programAddress(programs.vector, [utf8("vector"), seed]);
  const systemWallet = deriver.programAddress(programs.vector, [fromBase58(wallet)]);

  return { wallet, systemWallet, owner, tail };
}

export function ownerKey(programs: VectorPrograms, owner: CreateOwner): OwnerKey {
  const key = owner.scheme === "ed25519" ? fromBase58(owner.key) : fromBase64(owner.publicKey);
  const length = owner.scheme === "ed25519" ? ED25519_KEY_BYTES : ML_DSA_44_KEY_BYTES;
  if (key.length !== length) throw new VectorCreateRefused("the owner key has the wrong length");

  return {
    key,
    verifier: owner.scheme === "ed25519" ? programs.ed25519Verifier : programs.mlDsa44Verifier,
  };
}

/// The scope tag, the scope address (zero for an own scope) and the index, as Vector stores them
/// after the key.
function identityTail(scope: ScopeName, index: number): Uint8Array {
  if (!Number.isInteger(index) || index < 0 || index > 0xffff) {
    throw new VectorCreateRefused("the wallet index is not a u16");
  }

  const tail = new Uint8Array(IDENTITY_TAIL_BYTES);
  tail[0] = scope.kind === "own" ? OWN_TAG : SHARED_TAG;
  if (scope.kind === "shared") tail.set(fromBase58(scope.address), 1);
  tail.set(u16le(index), 33);

  return tail;
}

/// The `Expand` instructions after the first `Initialize`. An instruction grows an account by a
/// limited length, so an ML-DSA-44 key needs more of them. An Ed25519 key needs none.
function expandCount(owner: OwnerKey): number {
  const mlDsa = owner.key.length === ML_DSA_44_KEY_BYTES;
  const whole =
    VECTOR_KEY_OFFSET +
    owner.key.length +
    IDENTITY_TAIL_BYTES +
    (mlDsa ? ML_DSA_44_ADDED_BYTES : 0);
  const written = VECTOR_KEY_OFFSET + owner.key.length + IDENTITY_TAIL_BYTES;

  let length = written;
  let limit = MAX_ACCOUNT_GROWTH;
  let expands = 0;
  for (;;) {
    while (length + EXPAND_BYTES <= limit) {
      if (length === whole) return expands;

      length = Math.min(whole, length + EXPAND_BYTES);
    }

    limit = length + MAX_ACCOUNT_GROWTH;
    expands += 1;
  }
}

export interface ExpectedInstruction extends DecodedInstruction {
  name: string;
}

export const signerWritable = (address: string) => ({ address, signer: true, writable: true });
export const writable = (address: string) => ({ address, signer: false, writable: true });
export const readonly = (address: string) => ({ address, signer: false, writable: false });

export function vectorInstruction(
  programs: VectorPrograms,
  verifier: string,
  payer: string,
  wallet: string,
  data: number[]
): ExpectedInstruction {
  return {
    name: data.length === 1 ? "Vector Expand" : "Vector Initialize",
    program: programs.vector,
    accounts: [
      signerWritable(payer),
      writable(wallet),
      readonly(SYSTEM_PROGRAM),
      readonly(verifier),
    ],
    data: Uint8Array.from(data),
  };
}

export const ownScopeAddress = (
  deriver: AddressDeriver,
  registry: string,
  systemWallet: string
): string => deriver.programAddress(registry, [utf8("scope"), fromBase58(systemWallet)]);

/// The own scope of the wallet, and the permissionless instruction that creates it.
export async function ownScopeOf(
  deriver: AddressDeriver,
  registry: string,
  payer: string,
  systemWallet: string
): Promise<{ address: string; creation: ExpectedInstruction }> {
  const ownScope = ownScopeAddress(deriver, registry, systemWallet);
  const scopeDefaults = deriver.programAddress(registry, [utf8("scope defaults")]);
  const discriminator = (await sha256(utf8("global:create_own_scope"))).slice(0, 8);

  return {
    address: ownScope,
    creation: {
      name: "registry create_own_scope",
      program: registry,
      accounts: [
        signerWritable(payer),
        readonly(systemWallet),
        readonly(scopeDefaults),
        writable(ownScope),
        readonly(SYSTEM_PROGRAM),
      ],
      data: discriminator,
    },
  };
}

/// A wallet that follows a shared scope registers a counter with each guard of the scope.
export function guardRegistrations(
  deriver: AddressDeriver,
  scope: FollowedScope,
  payer: string,
  systemWallet: string
): ExpectedInstruction[] {
  return scope.guards.map((guard) => ({
    name: "guard registration",
    program: guard.program,
    accounts: [
      signerWritable(payer),
      readonly(scope.address),
      readonly(guard.config),
      readonly(systemWallet),
      writable(guardCounter(deriver, scope.address, guard, systemWallet)),
      readonly(SYSTEM_PROGRAM),
    ],
    data: GUARD_REGISTER,
  }));
}

/// The Anchor discriminator of the scope guard's `register`.
const GUARD_REGISTER = Uint8Array.of(0xd3, 0x7c, 0x43, 0x0f, 0xd3, 0xc2, 0xb2, 0xf0);

/// The counter of `systemWallet` at `guard` of the scope `scope`.
export const guardCounter = (
  deriver: AddressDeriver,
  scope: string,
  guard: GuardTarget,
  systemWallet: string
): string =>
  deriver.programAddress(guard.program, [
    utf8(GUARD_COUNTER_SEED),
    fromBase58(scope),
    fromBase58(systemWallet),
  ]);

const SCOPE_ACCOUNT_DISCRIMINATOR = [212, 27, 141, 63, 221, 164, 102, 214];
const SCOPE_GUARD_COUNT_OFFSET = 8 + 109;
const SCOPE_FIRST_GUARD_OFFSET = 8 + 116;
const SCOPE_GUARD_BYTES = 98;
const MAX_SCOPE_GUARDS = 4;
const SCOPE_HEADER_END = 536;

/// Every guard of a scope account of the program `registry`. Throws on an account that is no scope,
/// and on a guard that the page does not know.
export const scopeGuardsOf = (account: PageAccount, registry: string): KnownGuard[] =>
  scopeGuardTargetsOf(account, registry).map((target) => KnownGuard.of(target));

/// Every guard that a scope account of the program `registry` names. Throws on an account that is no
/// scope.
export function scopeGuardTargetsOf({ owner, data }: PageAccount, registry: string): GuardTarget[] {
  if (
    owner !== registry ||
    data.length < SCOPE_HEADER_END ||
    SCOPE_ACCOUNT_DISCRIMINATOR.some((byte, at) => data[at] !== byte) ||
    (data[SCOPE_GUARD_COUNT_OFFSET] ?? 0) > MAX_SCOPE_GUARDS
  ) {
    throw new VectorCreateRefused("the scope account is not a registry scope");
  }

  return Array.from({ length: data[SCOPE_GUARD_COUNT_OFFSET] ?? 0 }, (_, slot) => {
    const at = SCOPE_FIRST_GUARD_OFFSET + slot * SCOPE_GUARD_BYTES;

    return {
      program: base58(data.slice(at, at + 32)),
      config: base58(data.slice(at + 32, at + 64)),
    };
  });
}

function systemTransfer(
  payer: string,
  systemWallet: string,
  lamports: bigint
): ExpectedInstruction {
  return {
    name: "funding transfer",
    program: SYSTEM_PROGRAM,
    accounts: [signerWritable(payer), writable(systemWallet)],
    data: concat([Uint8Array.from(SYSTEM_TRANSFER), u64le(lamports)]),
  };
}

/// One message holds the payer as its only signer, bounded budget values, and the expected
/// instructions in order. A v1 message holds no ComputeBudget instruction, so any extra
/// instruction fails the comparison.
export function reviewMessage(
  position: number,
  encoded: string,
  payer: string,
  expected: readonly ExpectedInstruction[]
): void {
  const label = `message ${position + 1}`;
  const message = decode(encoded, label);
  if (message.signerCount !== 1 || message.accounts[0]?.address !== payer) {
    throw new VectorCreateRefused(`${label} is not signed by the payer alone`);
  }

  reviewBudget(message, label);
  if (message.instructions.length !== expected.length) {
    throw new VectorCreateRefused(
      `${label} holds ${message.instructions.length} instructions, and the page expects ${expected.length}`
    );
  }

  expected.forEach((instruction, at) => {
    const found = message.instructions[at];
    if (found === undefined || !sameInstruction(found, instruction)) {
      throw new VectorCreateRefused(
        `instruction ${at + 1} of ${label} is not the expected ${instruction.name}`
      );
    }
  });

  reviewRoles(message, expected, label);
}

function decode(encoded: string, label: string): DecodedV1Message {
  try {
    return decodeV1Message(fromBase64(encoded));
  } catch (cause) {
    throw new VectorCreateRefused(
      `${label} does not decode: ${cause instanceof Error ? cause.message : String(cause)}`
    );
  }
}

/// A role holds for a whole message. So the message holds exactly the accounts of the expected
/// instructions, each with the role that those instructions give it together.
function reviewRoles(
  message: DecodedV1Message,
  expected: readonly DecodedInstruction[],
  label: string
): void {
  const merged = new Map<string, { signer: boolean; writable: boolean }>();
  const merge = (address: string, signer: boolean, writable: boolean) => {
    const known = merged.get(address);
    merged.set(address, {
      signer: (known?.signer ?? false) || signer,
      writable: (known?.writable ?? false) || writable,
    });
  };
  for (const instruction of expected) {
    merge(instruction.program, false, false);
    for (const account of instruction.accounts)
      merge(account.address, account.signer, account.writable);
  }

  const same =
    message.accounts.length === merged.size &&
    message.accounts.every((account) => {
      const wanted = merged.get(account.address);

      return wanted?.signer === account.signer && wanted.writable === account.writable;
    });
  if (!same) throw new VectorCreateRefused(`${label} holds other accounts or roles than expected`);
}

/// The service sets the compute limit, the loaded data limit and the heap, and no priority fee.
export function reviewBudget({ config }: DecodedV1Message, label: string): void {
  const within = (value: number | null, maximum: number) => value === null || value <= maximum;
  if (
    (config.priorityFee ?? 0n) !== 0n ||
    !within(config.computeUnitLimit, MAX_COMPUTE_UNITS) ||
    !within(config.loadedAccountsDataSizeLimit, MAX_LOADED_ACCOUNTS_DATA_BYTES) ||
    !within(config.heapSize, MAX_HEAP_BYTES)
  ) {
    throw new VectorCreateRefused(`${label} sets a fee or a budget outside the page's bounds`);
  }
}

/// The roles are compared per message, by `reviewRoles`, so an instruction compares by address.
export function sameInstruction(found: DecodedInstruction, expected: DecodedInstruction): boolean {
  return (
    found.program === expected.program &&
    equal(found.data, expected.data) &&
    found.accounts.length === expected.accounts.length &&
    found.accounts.every((account, at) => account.address === expected.accounts[at]?.address)
  );
}

export const utf8 = (text: string): Uint8Array => new TextEncoder().encode(text);

export async function sha256(bytes: Uint8Array): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", new Uint8Array(bytes)));
}
