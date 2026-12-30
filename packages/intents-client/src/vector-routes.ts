// The Vector wallet routes of the service, for an Ed25519 owner or an ML-DSA-44 owner.

import { z } from "zod";

import { StepBuilderSchema } from "#/builder-program";
import { post } from "#/service";
import type {
  Created,
  Discovered,
  HeldBackVersion,
  Prepared,
  PreparedCancel,
  Relayed,
  Scheme,
  ScopeSetupMessages,
  Submitted,
} from "#/service-types";

/** The signature scheme of an owner. A request that leaves it out names an Ed25519 owner. */
export type OwnerScheme = Scheme;

/** An Ed25519 owner is a base58 public key. An ML-DSA-44 owner is a base64 public key of 1,312 bytes. */
export interface CreateVectorWalletRequest {
  owner: string;
  scheme?: OwnerScheme;
  payer: string;
  /// A shared scope that the wallet's first text follows. The first message creates the own scope,
  /// and registers the wallet with each guard of this scope.
  follows?: string | null;
  index: number;
  /// Lamports, as a decimal string or a number, that the create sends from the payer to the system
  /// wallet. The wallet then pays the rent of its first signed text, such as `bunker.open`.
  fundLamports?: string | number;
}

export interface DiscoverVectorWalletsRequest {
  owner: string;
  scheme?: OwnerScheme;
  through: number;
  wallets?: string[];
}

export interface PrepareVectorIntentRequest {
  wallet: string;
  plan: unknown;
  relay?: boolean;
  lookupTables?: string[];
  /** A relayed ML-DSA-44 text only: the page's Ed25519 payer, which writes and funds the signature buffer. */
  signatureWriter?: string;
}

/**
 * A cancel moves one nonce and runs nothing. Without `lane` it moves the main nonce, which stops
 * every unsent text. With `lane`, a nonce account of the wallet, it stops only that lane's texts.
 * Without `relay`, the payer signs and pays the transaction that `submitVectorIntent` returns. With
 * `relay`, the vault pays the relay's fee and Kora sends the cancel, so the request names no payer.
 * The service refuses a relay unless the wallet has an editable own scope with no guard and the
 * verifier runs. The refusal says to send an unpaid cancel.
 */
export interface CancelVectorTextsRequest {
  wallet: string;
  lane?: string | null;
  payer?: string;
  relay?: boolean;
}

/**
 * The signature is base64: 64 bytes for Ed25519, 2,420 bytes for ML-DSA-44. `envelope` is the base64
 * header of the off-chain message that an Ed25519 owner's wallet signed around the text, as
 * `vectorEnvelope` builds it. Without it, the owner signed the raw text.
 */
export interface SubmitVectorIntentRequest {
  preview: string;
  signature: string;
  envelope?: string;
}

/** The scope and the first wallet that `owner` creates, with the scope's rules and guard cap. */
export interface SetupVectorWalletRequest {
  owner: string;
  scopeIndex: number;
  walletIndex: number;
  rules: string[];
  guardLamports: string | null;
}

/** A base58 Ed25519 signature of a relayed message by a key beside Kora. */
export interface CoSignature {
  address: string;
  signature: string;
}

/** A relayed submit whose new accounts' keys signed `messageBytes`. Kora signs first and sends it. */
export interface RelayVectorIntentRequest {
  messageBytes: string;
  signatures: CoSignature[];
  /** The base58 writer of the signature buffer that an ML-DSA-44 `Verify` reads. */
  signatureWriter?: string;
}

// Each schema is checked against the type that the service generates, so a field that the service
// adds fails to compile here.
const scheme = z.enum(["ed25519", "mlDsa44"]) satisfies z.ZodType<Scheme>;
const opened = {
  wallet: z.string(),
  systemWallet: z.string(),
  scope: z.string(),
  index: z.number(),
};
const signed = {
  messageBytes: z.string(),
  lastValidBlockHeight: z.number(),
  coSigners: z.array(z.string()),
  setupMessages: z.array(z.string()),
};
const previewed = {
  preview: z.string(),
  text: z.string(),
  message: z.string(),
  scheme,
  signer: z.string(),
  wallet: z.string(),
  systemWallet: z.string(),
};

const CreatedSchema = z.object({
  ...opened,
  lastValidBlockHeight: z.number(),
  messages: z.array(z.string()),
}) satisfies z.ZodType<Created>;

const ScopeSetupSchema = z.object({
  ...opened,
  messages: z.array(z.string()),
}) satisfies z.ZodType<ScopeSetupMessages>;

const DiscoveredSchema = z.object({
  wallets: z.array(
    z.object({ ...opened, address: z.string(), migrated: z.boolean() }).omit({ wallet: true })
  ),
}) satisfies z.ZodType<Discovered>;

/// A newer version that the wallet's minimum version age holds back. The estimates are `null` when
/// the service has no slot time of the cluster.
export const HeldBackSchema = z.object({
  document: z.string(),
  used: z.string().nullable(),
  newer: z.string(),
  secondsLeft: z.number(),
  minimumSeconds: z.number(),
}) satisfies z.ZodType<HeldBackVersion>;

const PreparedSchema = z.object({
  ...previewed,
  display: z.string(),
  guarantees: z.array(z.array(z.string())),
  keptOutputs: z.array(z.object({ name: z.string(), kind: z.string(), value: z.string() })),
  chained: z.array(
    z.array(
      z.object({
        input: z.string(),
        from: z.object({ intent: z.number(), output: z.string() }),
        measurement: z.enum(["increase", "field"]),
        spends: z.boolean(),
        estimate: z.object({ amount: z.string(), mint: z.string().nullable() }),
      })
    )
  ),
  measuredMints: z.array(z.array(z.object({ output: z.string(), mint: z.string() }))),
  alsoRuns: z.array(z.string()),
  heldBack: z.array(HeldBackSchema),
  implementations: z.array(z.string()),
  builders: z.array(StepBuilderSchema),
}) satisfies z.ZodType<Prepared>;

const SubmittedSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("landed"), signature: z.string() }),
  z.object({ kind: z.literal("sign"), ...signed }),
  z.object({
    kind: z.literal("buffered"),
    ...signed,
    signatureBufferMessages: z.array(z.string()),
    closeMessageBytes: z.string(),
    signatureWriter: z.string().exactOptional(),
  }),
]) satisfies z.ZodType<Submitted>;

const PreparedCancelSchema = z.object({
  ...previewed,
  lane: z.string().nullable(),
}) satisfies z.ZodType<PreparedCancel>;

const RelayedSchema = z.object({ signature: z.string() }) satisfies z.ZodType<Relayed>;

/// A followed scope that does not exist, or that the registry does not own, makes the route refuse.
export const createVectorWallet = (service: string, request: CreateVectorWalletRequest) =>
  post(service, "/v1/vector-wallets/create", request, CreatedSchema);

export const setupVectorWallet = (service: string, request: SetupVectorWalletRequest) =>
  post(service, "/v1/vector-wallets/setup", request, ScopeSetupSchema);

export const discoverVectorWallets = (service: string, request: DiscoverVectorWalletsRequest) =>
  post(service, "/v1/vector-wallets/discover", request, DiscoveredSchema);

export const prepareVectorIntent = (service: string, request: PrepareVectorIntentRequest) =>
  post(service, "/v1/vector-wallets/prepare", request, PreparedSchema);

export const submitVectorIntent = (service: string, request: SubmitVectorIntentRequest) =>
  post(service, "/v1/vector-wallets/submit", request, SubmittedSchema);

export const cancelVectorTexts = (service: string, request: CancelVectorTextsRequest) =>
  post(service, "/v1/vector-wallets/cancel", request, PreparedCancelSchema);

export const relayVectorIntent = (service: string, request: RelayVectorIntentRequest) =>
  post(service, "/v1/vector-wallets/relay", request, RelayedSchema);
