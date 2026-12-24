// The page's review of the transactions that create a shared scope and its first wallet. The wallet
// has its own scope, and its first signed text follows the shared scope. The page builds the
// transactions from its own request, and it refuses any difference.

import { fromBase58 } from "#/encoding";
import { concat } from "#/transaction-layout";
import {
  type AddressDeriver,
  deriveVectorWallet,
  type ExpectedInstruction,
  guardRegistrations,
  INITIALIZE,
  KnownGuard,
  ownScopeOf,
  readonly,
  reviewMessage,
  SCOPE_GUARD_PROGRAM,
  SYSTEM_PROGRAM,
  sha256,
  signerWritable,
  utf8,
  VectorCreateRefused,
  type VectorPrograms,
  vectorInstruction,
  writable,
} from "#/vector-create-review";

/// The tags of the registry's `ScopeUpdate` that a setup sends.
const SCOPE_UPDATE_TAG = { AddGuard: 3, SetAuthority: 7 } as const;

const MAX_U64 = (1n << 64n) - 1n;
const MAX_RULES = 8;
const MAX_RULE_BYTES = 94;
const SCOPE_CREATE_LOCK = 0;
const SCOPE_MAXIMUM_AGE_SECONDS = 300;
/// The period of the guard's cap that a setup writes.
export const GUARD_WINDOW_SECONDS = 60;
const GUARD_CONFIG_VERSION = [1, 1, 0, 0, 0, 0, 0, 0];
const GUARD_CONFIG_PADDING_BYTES = 656;
const SOL_MINT = new Uint8Array(32);
const ENTRY_WITHOUT_LIMITS_AND_PINS = new Uint8Array(6);

/// What the page asked `POST /v1/vector-wallets/setup` to create. The owner is an Ed25519 key that
/// pays and signs every message.
export interface ScopeSetupRequest {
  programs: VectorPrograms;
  owner: string;
  scopeIndex: number;
  walletIndex: number;
  rules: readonly string[];
  /// The SOL cap per guard window, or `null` for a scope without a guard.
  guardLamports: bigint | null;
  /// The base64 v1 messages of the service's answer, in the order that they land.
  messages: readonly string[];
}

export interface ReviewedScopeSetup {
  wallet: string;
  systemWallet: string;
  /// The shared scope that the wallet follows.
  scope: string;
  ownScope: string;
}

/// Derives the scope and the wallet from the owner key and the indexes, then compares each message
/// with the instructions that the page expects. Throws `VectorCreateRefused` on any difference.
export async function reviewScopeSetup(
  deriver: AddressDeriver,
  request: ScopeSetupRequest
): Promise<ReviewedScopeSetup> {
  const { programs, owner: payer } = request;
  const ownerKey = fromBase58(payer);
  const scope = deriver.programAddress(programs.registry, [
    utf8("scope"),
    ownerKey,
    u16(request.scopeIndex, "scope index"),
  ]);
  const { wallet, systemWallet, owner, tail } = await deriveVectorWallet(
    deriver,
    programs,
    { scheme: "ed25519", key: payer },
    { kind: "own" },
    request.walletIndex
  );
  const ownScope = await ownScopeOf(deriver, programs.registry, payer, systemWallet);
  const guard = guardOf(deriver, request, scope);
  const registry = programs.registry;
  const update = { registry, payer, scope, pending: scopeChange(deriver, registry, scope) };
  const create = await scopeCreate(registry, payer, scope, request);
  const initialize = vectorInstruction(programs, owner.verifier, payer, wallet, [
    INITIALIZE,
    ...owner.key,
    ...tail,
  ]);
  const finish = [
    ownScope.creation,
    ...(guard === null
      ? []
      : [
          ...guardRegistrations(
            deriver,
            { address: scope, guards: [guard.target] },
            payer,
            systemWallet
          ),
          await scopeUpdate(update, "AddGuard", [
            ...fromBase58(guard.target.program),
            ...fromBase58(guard.target.config),
          ]),
        ]),
    await scopeUpdate(update, "SetAuthority", [...fromBase58(systemWallet)]),
    initialize,
  ];
  const expected = [
    [create],
    ...(guard === null ? [] : [[guardConfiguration(payer, scope, guard)]]),
    finish,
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

  return { wallet, systemWallet, scope, ownScope: ownScope.address };
}

interface ScopeGuard {
  target: KnownGuard;
  lamports: bigint;
}

/// The lamport cap that the owner typed. The review refuses a text that is no whole number.
export function guardCapOf(lamports: string): bigint {
  if (!/^\d+$/.test(lamports))
    throw new VectorCreateRefused("the guard cap is not a lamport amount");

  return BigInt(lamports);
}

function guardOf(
  deriver: AddressDeriver,
  request: ScopeSetupRequest,
  scope: string
): ScopeGuard | null {
  if (request.guardLamports === null) return null;

  if (request.guardLamports <= 0n || request.guardLamports > MAX_U64) {
    throw new VectorCreateRefused("the guard cap is not a positive u64 lamport amount");
  }

  const config = deriver.programAddress(SCOPE_GUARD_PROGRAM, [utf8("guard"), fromBase58(scope)]);

  return {
    target: KnownGuard.of({ program: SCOPE_GUARD_PROGRAM, config }),
    lamports: request.guardLamports,
  };
}

async function scopeCreate(
  registry: string,
  payer: string,
  scope: string,
  request: ScopeSetupRequest
): Promise<ExpectedInstruction> {
  const rules = request.rules.map((rule) => utf8(rule));
  if (rules.length > MAX_RULES || rules.some((rule) => rule.length > MAX_RULE_BYTES)) {
    throw new VectorCreateRefused(
      `a setup holds up to ${MAX_RULES} scope rules of ${MAX_RULE_BYTES} bytes each`
    );
  }

  return {
    name: "registry scope_create",
    program: registry,
    accounts: [signerWritable(payer), writable(scope), readonly(SYSTEM_PROGRAM)],
    data: concat([
      await discriminator("scope_create"),
      u16(request.scopeIndex, "scope index"),
      fromBase58(payer),
      Uint8Array.of(SCOPE_CREATE_LOCK),
      u32(SCOPE_MAXIMUM_AGE_SECONDS),
      u32(rules.length),
      ...rules.flatMap((rule) => [u32(rule.length), rule, ENTRY_WITHOUT_LIMITS_AND_PINS]),
    ]),
  };
}

/// The Anchor discriminator of the scope guard's `configure`.
const GUARD_CONFIGURE = Uint8Array.of(0xf5, 0x07, 0x6c, 0x75, 0x5f, 0xc4, 0x36, 0xd9);

function guardConfiguration(payer: string, scope: string, guard: ScopeGuard): ExpectedInstruction {
  const solLimit = concat([
    SOL_MINT,
    u32(GUARD_WINDOW_SECONDS),
    Uint8Array.of(1, 0, 0, 0),
    u64(guard.lamports),
  ]);

  return {
    name: "guard configuration",
    program: guard.target.program,
    accounts: [
      signerWritable(payer),
      readonly(scope),
      writable(guard.target.config),
      readonly(SYSTEM_PROGRAM),
    ],
    data: concat([
      GUARD_CONFIGURE,
      Uint8Array.from(GUARD_CONFIG_VERSION),
      fromBase58(scope),
      solLimit,
      new Uint8Array(GUARD_CONFIG_PADDING_BYTES),
    ]),
  };
}

interface ScopeUpdateAccounts {
  registry: string;
  payer: string;
  scope: string;
  pending: string;
}

async function scopeUpdate(
  { registry, payer, scope, pending }: ScopeUpdateAccounts,
  kind: keyof typeof SCOPE_UPDATE_TAG,
  argument: number[]
): Promise<ExpectedInstruction> {
  return {
    name: `registry update_scope ${kind}`,
    program: registry,
    accounts: [writable(scope), signerWritable(payer), readonly(SYSTEM_PROGRAM), writable(pending)],
    data: concat([
      await discriminator("update_scope"),
      Uint8Array.of(SCOPE_UPDATE_TAG[kind]),
      Uint8Array.from(argument),
    ]),
  };
}

/// The registry account that holds the scope's pending loosening.
function scopeChange(deriver: AddressDeriver, registry: string, scope: string): string {
  return deriver.programAddress(registry, [utf8("scope_change"), fromBase58(scope)]);
}

async function discriminator(name: string): Promise<Uint8Array> {
  return (await sha256(utf8(`global:${name}`))).slice(0, 8);
}

function u16(value: number, name: string): Uint8Array {
  if (!Number.isInteger(value) || value < 0 || value > 0xffff) {
    throw new VectorCreateRefused(`the ${name} is not a u16`);
  }

  const bytes = new Uint8Array(2);
  new DataView(bytes.buffer).setUint16(0, value, true);

  return bytes;
}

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
