// The Vector account routes of the service, and the addresses of a Vector account that the page
// derives itself. The service lists the wallets of one key, and the page keeps only the ones whose
// address its own derivation reproduces, so a service cannot name another account as the owner's.

import { fromBase58, toBase64 } from "@intents/client/encoding";
import type { ChainedInput } from "@intents/client/service";
import {
  type CreateOwner,
  DEVNET_VECTOR_PROGRAMS,
  KnownGuard,
} from "@intents/client/vector-create-review";
import { guardCapOf } from "@intents/client/vector-setup-review";
import { z } from "zod";

import { utf8 } from "@/devnet/bytes";
import type { OwnerTextSignature } from "@/devnet/owner";
import { REGISTRY } from "@/devnet/registry-labels";
import { readScope } from "@/devnet/scope";
import { serviceCall } from "@/devnet/service-call";
import { servicePost } from "@/devnet/service-http";
import {
  deriveVectorWallet,
  programAddress,
  reviewScopeSetup,
  reviewVectorCreate,
} from "@/devnet/verifier";

export const VECTOR_PROGRAM = DEVNET_VECTOR_PROGRAMS.vector;
export const ED25519_VERIFIER = DEVNET_VECTOR_PROGRAMS.ed25519Verifier;
export const ML_DSA_44_VERIFIER = DEVNET_VECTOR_PROGRAMS.mlDsa44Verifier;

/// One discovery batch loads at most 100 addresses, so the derived part stays well below that.
const DISCOVERY_THROUGH = 9;

/// The scope that a wallet's identity names. An own scope is the registry account at the wallet's
/// system wallet, and a shared scope is an account that other wallets can name too.
export type IdentityScope = { kind: "own" } | { kind: "shared"; address: string };

/// The own scope of a wallet that exists, with the address of its account.
export type WalletScope = { kind: "own"; address: string };

export const OWN_SCOPE: IdentityScope = { kind: "own" };

/// The account of the own scope of the wallet whose system wallet is `vault`.
export function ownScopeAddress(vault: string): Promise<string> {
  return programAddress(REGISTRY, [utf8("scope"), fromBase58(vault)]);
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
  /// content, such as the registration with a guard of a followed scope.
  alsoRuns: string[];
  /// Of each intent, the inputs that read an earlier intent. The text states no estimate.
  chained: ChainedInput[][];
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
  chained: z
    .array(
      z.array(
        z.object({
          input: z.string(),
          from: z.object({ intent: z.number(), output: z.string() }),
          estimate: z.object({ amount: z.string().regex(/^\d+$/), mint: z.string() }),
        })
      )
    )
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
/// of its public key, and its Vector account derives from that whole key. `identity` is the base58 of
/// the key's SHA-256 hash, which names the owner on chain.
export type OwnerRoute =
  | { scheme: "ed25519"; owner: string }
  | { scheme: "mlDsa44"; owner: string; identity: string };

const ownerOf = (route: OwnerRoute): CreateOwner =>
  route.scheme === "ed25519"
    ? { scheme: "ed25519", key: route.owner }
    : { scheme: "mlDsa44", publicKey: route.owner };

export interface Identity {
  owner: CreateOwner;
  scope: IdentityScope;
  index: number;
}

/// The Vector account and its vault for an identity, as Vector derives them.
export async function deriveWallet({
  owner,
  scope,
  index,
}: Identity): Promise<Pick<VectorWallet, "address" | "vault">> {
  const derived = await deriveVectorWallet(owner, scope, index);

  return { address: derived.wallet, vault: derived.systemWallet };
}

/// The wallets of `owner` that the service finds, and that the page's own derivation confirms. A
/// wallet that a `Migrate` moved here cannot be derived from this key, so only its vault is checked.
export async function discoverWallets(
  route: OwnerRoute,
  recorded: readonly string[]
): Promise<VectorWallet[]> {
  const found = await serviceCall(() =>
    servicePost(
      "/v1/vector-wallets/discover",
      {
        owner: route.owner,
        scheme: route.scheme,
        through: DISCOVERY_THROUGH,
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

      const own = await deriveWallet({
        owner: ownerOf(route),
        scope: OWN_SCOPE,
        index: card.index,
      });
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

/// The scope that a card names, or `null` when it is not the own scope at the wallet's vault.
async function confirmedScope(
  card: Pick<z.infer<typeof Card>, "scope">,
  vault: string
): Promise<WalletScope | null> {
  return card.scope === (await ownScopeAddress(vault))
    ? { kind: "own", address: card.scope }
    : null;
}

/// The messages that open the wallet at `index`, in the order that they land. The payer signs and
/// pays each one: the owner's wallet for an Ed25519 owner, and the page's payer otherwise. The first
/// message creates the own scope, and registers the wallet with each guard of `follows`. The page
/// rebuilds the transactions that it expects and refuses the service's on any difference.
export async function createWallet(
  route: OwnerRoute,
  index: number,
  follows: string | null,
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
        ...(follows === null ? {} : { follows }),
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
    follows:
      follows === null
        ? null
        : { address: follows, guards: (await readScope(follows)).guards.map(KnownGuard.of) },
    owner: ownerOf(route),
    index,
    payer,
    fundLamports: fundLamports ?? null,
    messages,
  });
  if (
    created.wallet !== own.wallet ||
    created.systemWallet !== own.systemWallet ||
    created.scope !== own.scope
  )
    throw new Error("The service named another wallet than the key derives.");

  return {
    wallet: {
      address: own.wallet,
      vault: own.systemWallet,
      scope: { kind: "own", address: own.scope },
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

/// The transactions that create a shared scope and open a wallet with its own scope, in the order
/// that they land. The wallet's first text follows the shared scope `follows`.
export async function createScopedWallet(
  owner: string,
  choice: ScopeSetupChoice
): Promise<{ wallet: VectorWallet; follows: string; messages: string[] }> {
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
  const own = await reviewScopeSetup({
    owner,
    scopeIndex: choice.scopeIndex,
    walletIndex: choice.walletIndex,
    rules: choice.rules,
    guardLamports: choice.guardLamports === null ? null : guardCapOf(choice.guardLamports),
    messages: setup.messageBytes,
  });
  if (
    setup.wallet !== own.wallet ||
    setup.systemWallet !== own.systemWallet ||
    setup.scope !== own.scope
  )
    throw new Error("The service named another wallet than the key derives.");

  return {
    wallet: {
      address: own.wallet,
      vault: own.systemWallet,
      scope: { kind: "own", address: own.ownScope },
      index: choice.walletIndex,
      migrated: false,
    },
    follows: own.scope,
    messages: setup.messageBytes,
  };
}

export interface PrepareRequest {
  wallet: VectorWallet;
  /// The owner as its route names it, which must be the signer of the returned text.
  owner: string;
  /// The key that pays when the owner sends the transaction. Default: the owner.
  feePayer?: string;
  /// One intent, or several intents that the owner signs as one text.
  intents: readonly unknown[];
  /// Kora sends the transaction and the vault pays its fee. Without it, the owner pays.
  relay: boolean;
  /// The payer of an ML-DSA-44 owner, which writes the signature buffer of a relayed text.
  signatureWriter?: string;
}

/// The body of `POST /v1/vector-wallets/prepare`. A relayed plan names no fee payer, because the
/// service sets the relay's.
export function prepareBody({
  wallet,
  owner,
  feePayer = owner,
  intents,
  relay,
  signatureWriter,
}: PrepareRequest): Record<string, unknown> {
  return {
    wallet: wallet.address,
    relay,
    ...(signatureWriter === undefined ? {} : { signatureWriter }),
    plan: {
      spec: "intents@1",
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

/// Kora sends `messageBytes` once it holds the signature of each new key. `signatureWriter` is
/// the payer that wrote the signature buffer, when the `Verify` reads one. Answers the signature
/// of the landed transaction.
export async function relaySigned(
  messageBytes: string,
  signatures: readonly CoSignature[],
  signatureWriter?: string
): Promise<string> {
  const sent = await serviceCall(() =>
    servicePost(
      "/v1/vector-wallets/relay",
      { messageBytes, signatures, ...(signatureWriter === undefined ? {} : { signatureWriter }) },
      z.object({ signature: z.string() })
    )
  );

  return sent.signature;
}
