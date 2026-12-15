// The Vector account routes of the service, and the addresses of a Vector account that the page
// derives itself. The service lists the wallets of one key, and the page keeps only the ones whose
// address its own derivation reproduces, so a service cannot name another account as the owner's.

import { fromBase58, toBase64 } from "@intents/client/encoding";
import { DEVNET_VECTOR_PROGRAMS } from "@intents/client/vector-create-review";
import { z } from "zod";

import { dataView, hash, utf8 } from "@/devnet/bytes";
import type { OwnerTextSignature } from "@/devnet/owner";
import { REGISTRY } from "@/devnet/registry-labels";
import { readScope } from "@/devnet/scope";
import { serviceCall } from "@/devnet/service-call";
import { servicePost } from "@/devnet/service-http";
import { programAddress, reviewVectorCreate } from "@/devnet/verifier";

export const VECTOR_PROGRAM = DEVNET_VECTOR_PROGRAMS.vector;
export const ED25519_VERIFIER = DEVNET_VECTOR_PROGRAMS.ed25519Verifier;
export const ML_DSA_44_VERIFIER = DEVNET_VECTOR_PROGRAMS.mlDsa44Verifier;

/// The registry's guard program. A scope that names it caps what its wallets send.
// biome-ignore lint/security/noSecrets: a public program id.
export const SCOPE_GUARD_PROGRAM = "3tjNFiqSj6MxhKw7vPn8hxkj6z5y4R2VvrfTNpMi42Tm";

/// One discovery batch loads at most 100 addresses, so the derived part stays well below that.
const DISCOVERY_THROUGH = 9;
const OWN_TAG = 0;
const SHARED_TAG = 1;
const ZERO_ADDRESS = new Uint8Array(32);

/// The scope that a wallet's identity names. An own scope is the registry account at the wallet's
/// system wallet, and a shared scope is an account that other wallets can name too.
export type IdentityScope = { kind: "own" } | { kind: "shared"; address: string };

/// The scope of a wallet that exists, with the address of its account.
export type WalletScope = { kind: "own"; address: string } | { kind: "shared"; address: string };

export const OWN_SCOPE: IdentityScope = { kind: "own" };

export const identityScopeOf = (scope: WalletScope): IdentityScope =>
  scope.kind === "own" ? OWN_SCOPE : { kind: "shared", address: scope.address };

/// The account of the own scope of the wallet whose system wallet is `vault`.
export function ownScopeAddress(vault: string): Promise<string> {
  return programAddress(REGISTRY, [utf8("scope"), fromBase58(vault)]);
}

/// The scope account that `scope` names for the wallet with system wallet `vault`.
export async function scopeOf(scope: IdentityScope, vault: string): Promise<WalletScope> {
  switch (scope.kind) {
    case "own":
      return { kind: "own", address: await ownScopeAddress(vault) };
    case "shared":
      return scope;
    default:
      return scope satisfies never;
  }
}

/// A Vector account of the owner's key. `vault` is its system PDA, which holds the funds and owns the
/// label book.
export interface VectorWallet {
  address: string;
  vault: string;
  /// The registry scope that limits the wallet.
  scope: WalletScope;
  index: number;
  /// A wallet that a `Migrate` moved to this key keeps the address of its first identity.
  migrated: boolean;
}

const Card = z.object({
  address: z.string(),
  systemWallet: z.string(),
  scope: z.string(),
  scopeKind: z.enum(["own", "shared"]),
  index: z.number().int().min(0).max(65_535),
  migrated: z.boolean(),
});

const Discovered = z.object({ wallets: z.array(Card) });

/// An Ed25519 create answers one `messageBytes`. An ML-DSA-44 create answers `messages`.
const Created = z.object({
  wallet: z.string(),
  systemWallet: z.string(),
  messageBytes: z.string().optional(),
  messages: z.array(z.string()).optional(),
  scope: z.string(),
  scopeKind: z.enum(["own", "shared"]),
  index: z.number().int(),
});

const ScopeSetup = z.object({
  wallet: z.string(),
  systemWallet: z.string(),
  scope: z.string(),
  index: z.number().int(),
  messageBytes: z.array(z.string()),
});

export interface VectorPreview {
  preview: string;
  text: string;
  signer: string;
  wallet: string;
  systemWallet: string;
  /// The sentence of the intent and the guarantees that the registry checks, when the service
  /// states them. The service renders both from the same document as the text.
  display: string[];
  guarantees: string[];
  keptOutputs: { name: string; kind: string; value: string }[];
  /// The unsigned transaction as v1 base64, which the page's review checks against the text.
  message: string;
  /// What the transaction also runs without the owner's signature: permissionless setup of fixed
  /// content that a Migrate needs, such as the creation of the wallet's own scope.
  alsoRuns: string[];
}

const Preview = z.object({
  preview: z.string(),
  text: z.string(),
  signer: z.string(),
  wallet: z.string(),
  systemWallet: z.string(),
  message: z.string(),
  alsoRuns: z.array(z.string()).default([]),
  display: z
    .string()
    .transform((sentence) => [sentence])
    .default([]),
  guarantees: z.array(z.string()).default([]),
  keptOutputs: z
    .array(z.object({ name: z.string(), kind: z.string(), value: z.string() }))
    .default([]),
});

const Submitted = z.object({
  signature: z.string().optional(),
  messageBytes: z.string().optional(),
  signatureBufferMessages: z.array(z.string()).default([]),
  closeMessageBytes: z.string().optional(),
  coSigners: z.array(z.string()).default([]),
});

/// How a route names the owner. An Ed25519 owner is its base58 key. An ML-DSA-44 owner is the base64
/// of its public key, and its Vector account derives from the SHA-256 hash of that key.
export type OwnerRoute =
  | { scheme: "ed25519"; owner: string }
  | { scheme: "mlDsa44"; owner: string; identity: string };

/// The key that the account's address derives from, in base58.
const keyOf = (route: OwnerRoute): string =>
  route.scheme === "ed25519" ? route.owner : route.identity;

const verifierOf = (route: OwnerRoute): string =>
  route.scheme === "ed25519" ? ED25519_VERIFIER : ML_DSA_44_VERIFIER;

export interface Identity {
  /// The key's 32 bytes as base58.
  key: string;
  scope: IdentityScope;
  index: number;
}

/// The 35 bytes after the key in a Vector identity: a scope tag, the scope address (zero for an own
/// scope) and the index.
function identityTail({ scope, index }: Identity): Uint8Array {
  const tail = new Uint8Array(35);
  tail.set([scope.kind === "own" ? OWN_TAG : SHARED_TAG]);
  tail.set(scope.kind === "own" ? ZERO_ADDRESS : fromBase58(scope.address), 1);
  dataView(tail).setUint16(33, index, true);

  return tail;
}

/// The Vector account and its vault for an identity under `verifier`, as Vector derives them.
export async function deriveWallet(
  identity: Identity,
  verifier: string = ED25519_VERIFIER
): Promise<Pick<VectorWallet, "address" | "vault">> {
  const seed = await hash(
    Uint8Array.from([
      ...fromBase58(verifier),
      ...fromBase58(identity.key),
      ...identityTail(identity),
    ])
  );
  const address = await programAddress(VECTOR_PROGRAM, [utf8("vector"), seed]);
  const vault = await programAddress(VECTOR_PROGRAM, [fromBase58(address)]);

  return { address, vault };
}

/// The wallets of `owner` that the service finds, and that the page's own derivation confirms. A
/// wallet that a `Migrate` moved here cannot be derived from this key, so only its vault is checked.
export async function discoverWallets(
  route: OwnerRoute,
  scopes: readonly string[],
  recorded: readonly string[]
): Promise<VectorWallet[]> {
  const found = await serviceCall(() =>
    servicePost(
      "/v1/vector-wallets/discover",
      {
        owner: route.owner,
        scheme: route.scheme,
        through: DISCOVERY_THROUGH,
        scopes,
        wallets: recorded,
      },
      Discovered
    )
  );
  const checked = await Promise.all(
    found.wallets.map(async (card): Promise<VectorWallet | null> => {
      const vault = await programAddress(VECTOR_PROGRAM, [fromBase58(card.address)]);
      if (vault !== card.systemWallet) return null;

      const scope = await confirmedScope(card, vault);
      if (scope === null) return null;

      const own = await deriveWallet(
        { key: keyOf(route), scope: identityScopeOf(scope), index: card.index },
        verifierOf(route)
      );
      if (!card.migrated && own.address !== card.address) return null;

      return {
        address: card.address,
        vault: card.systemWallet,
        scope,
        index: card.index,
        migrated: card.migrated,
      };
    })
  );

  return checked.filter((wallet): wallet is VectorWallet => wallet !== null);
}

/// The scope that a card names, or `null` when an own scope is not the account at the wallet's vault.
async function confirmedScope(
  card: Pick<z.infer<typeof Card>, "scope" | "scopeKind">,
  vault: string
): Promise<WalletScope | null> {
  if (card.scopeKind === "shared") return { kind: "shared", address: card.scope };

  return card.scope === (await ownScopeAddress(vault))
    ? { kind: "own", address: card.scope }
    : null;
}

/// The messages that open the wallet at `index`, in the order that they land. The payer signs and
/// pays each one: the owner's wallet for an Ed25519 owner, and the page's payer otherwise. An own
/// scope sends no `scope`, and the service creates the scope with the first message. The page
/// rebuilds the transactions that it expects and refuses the service's on any difference.
export async function createWallet(
  route: OwnerRoute,
  index: number,
  scope: IdentityScope,
  payer: string,
  fundLamports?: bigint
): Promise<{ wallet: VectorWallet; messages: string[] }> {
  const created = await serviceCall(() =>
    servicePost(
      "/v1/vector-wallets/create",
      {
        owner: route.owner,
        scheme: route.scheme,
        payer,
        index,
        ...(scope.kind === "shared" ? { scope: scope.address } : {}),
        ...(fundLamports === undefined ? {} : { fundLamports: String(fundLamports) }),
      },
      Created
    )
  );
  const messages =
    created.messages ?? (created.messageBytes === undefined ? [] : [created.messageBytes]);
  if (messages.length === 0)
    throw new Error("The service returned no message that opens the wallet.");

  const own = await reviewVectorCreate({
    scope:
      scope.kind === "own" ? scope : { ...scope, guard: (await readScope(scope.address)).guard },
    owner:
      route.scheme === "ed25519"
        ? { scheme: "ed25519", key: route.owner }
        : { scheme: "mlDsa44", publicKey: route.owner },
    index,
    payer,
    fundLamports: fundLamports ?? null,
    messages,
  });
  if (
    created.wallet !== own.wallet ||
    created.systemWallet !== own.systemWallet ||
    created.scopeKind !== scope.kind ||
    created.scope !== own.scope
  )
    throw new Error("The service named another wallet than the key derives.");

  return {
    wallet: {
      address: own.wallet,
      vault: own.systemWallet,
      scope: { kind: scope.kind, address: own.scope },
      index,
      migrated: false,
    },
    messages,
  };
}

export interface ScopeSetupChoice {
  scopeIndex: number;
  walletIndex: number;
  /// The scope's rules, such as `org:chewing.glass`.
  rules: readonly string[];
  /// A cap on the SOL that the wallet sends in a window, in lamports, or `null` for no guard.
  guardLamports: string | null;
}

/// The transactions that create a shared scope and open a wallet under it, in the order that they
/// land.
export async function createScopedWallet(
  owner: string,
  choice: ScopeSetupChoice
): Promise<{ wallet: VectorWallet; messages: string[] }> {
  const setup = await serviceCall(() =>
    servicePost(
      "/v1/vector-wallets/setup",
      {
        owner,
        scopeIndex: choice.scopeIndex,
        walletIndex: choice.walletIndex,
        rules: choice.rules,
        guardLamports: choice.guardLamports,
      },
      ScopeSetup
    )
  );
  const scope: WalletScope = { kind: "shared", address: setup.scope };
  const own = await deriveWallet({ key: owner, scope, index: choice.walletIndex });
  if (setup.wallet !== own.address || setup.systemWallet !== own.vault)
    throw new Error("The service named another wallet than the key derives.");

  return {
    wallet: {
      address: own.address,
      vault: own.vault,
      scope,
      index: choice.walletIndex,
      migrated: false,
    },
    messages: setup.messageBytes,
  };
}

export interface PrepareRequest {
  wallet: VectorWallet;
  /// The owner as its route names it, which must be the signer of the returned text.
  owner: string;
  /// The key that pays when the owner sends the transaction. Default: the owner.
  feePayer?: string;
  /// One intent, or the intents of one flow that the owner signs once.
  intents: readonly unknown[];
  /// Kora sends the transaction and the vault pays its fee. Without it, the owner pays.
  relay: boolean;
}

/// The body of `POST /v1/vector-wallets/prepare`. A relayed plan names no fee payer, because the
/// service sets the relay's.
export function prepareBody({
  wallet,
  owner,
  feePayer = owner,
  intents,
  relay,
}: PrepareRequest): Record<string, unknown> {
  return {
    wallet: wallet.address,
    relay,
    plan: {
      spec: "sdp-intents@2",
      kind: "plan",
      ...(relay ? {} : { payers: { fee: feePayer } }),
      intents,
    },
  };
}

/// The text that the owner signs for one intent of `wallet`. The text names the wallet's nonce, so it
/// runs once and only on this wallet.
export async function prepareText(request: PrepareRequest): Promise<VectorPreview> {
  const { wallet, owner } = request;
  const preview = await serviceCall(() =>
    servicePost("/v1/vector-wallets/prepare", prepareBody(request), Preview)
  );
  if (
    preview.wallet !== wallet.address ||
    preview.systemWallet !== wallet.vault ||
    preview.signer !== owner
  )
    throw new Error("The service returned a text for another wallet or another signer.");

  return preview;
}

export interface SubmittedText {
  /// Set when the relay sent the transaction.
  signature: string | null;
  /// Set when the caller sends it: the compiled message to sign.
  messageBytes: string | null;
  /// The messages that fill an ML-DSA-44 owner's signature buffer, when the text does not hold the
  /// signature inline. They land before `messageBytes`.
  signatureBufferMessages: string[];
  /// The message that closes the signature buffer. It lands after `messageBytes`.
  closeMessageBytes: string | null;
  /// The keys of new accounts that sign a relayed message beside Kora. The page checks them.
  coSigners: string[];
}

export async function submitText(
  preview: string,
  { signature, envelope }: OwnerTextSignature
): Promise<SubmittedText> {
  const body = {
    preview,
    signature: toBase64(signature),
    ...(envelope === undefined ? {} : { envelope }),
  };
  const sent = await serviceCall(() => servicePost("/v1/vector-wallets/submit", body, Submitted));

  return {
    signature: sent.signature ?? null,
    messageBytes: sent.messageBytes ?? null,
    signatureBufferMessages: sent.signatureBufferMessages,
    closeMessageBytes: sent.closeMessageBytes ?? null,
    coSigners: sent.coSigners,
  };
}

/// A new key's signature of a relayed message, with its address and the signature in base58.
export interface CoSignature {
  address: string;
  signature: string;
}

/// Kora sends `messageBytes` once it holds the signature of each new key. Answers the signature
/// of the landed transaction.
export async function relaySigned(
  messageBytes: string,
  signatures: readonly CoSignature[]
): Promise<string> {
  const sent = await serviceCall(() =>
    servicePost(
      "/v1/vector-wallets/relay",
      { messageBytes, signatures },
      z.object({ signature: z.string() })
    )
  );

  return sent.signature;
}
