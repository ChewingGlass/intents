// An owner rotation in two steps. The current owner proposes the new key (`bunker/owner.propose`),
// which lists nothing. The new key accepts with its own proof, here or on another device through a
// link. An Ed25519 key signs and pays for its accept. An ML-DSA-44 key cannot sign a transaction, so
// it signs the accept text and the relay sponsors the accept.

import { base58, fromBase58, toBase64 } from "@sdp/intents-client/encoding";
import { OWNER_ED25519 } from "@sdp/intents-client/owner-signature";
import { OWNER_ML_DSA_44 } from "@sdp/owner-keys/signers/ml-dsa-44";
import { getWallets } from "@wallet-standard/app";
import type { UiWallet } from "@wallet-standard/ui";
import { BUNKER_PROGRAM } from "@/data";
import { runAdminIntent } from "@/devnet/admin-intent";
import { discriminator, ownerKeyAccount, servedBunker } from "@/devnet/bunker";
import { readOwnerRotation } from "@/devnet/bunker-state";
import { hash, u64le, utf8 } from "@/devnet/bytes";
import { service } from "@/devnet/config";
import { fail } from "@/devnet/errors";
import type { Instruction } from "@/devnet/legacy-message";
import { mlDsa44KeyRegistered } from "@/devnet/ml-dsa-44-key-account";
import type { OwnerSigner } from "@/devnet/owner";
import { type NewOwnerKey, type OwnerProposal, proposalQuery } from "@/devnet/proposal-link";
import { serviceCall } from "@/devnet/service-call";
import type { Session } from "@/devnet/session";
import { sendFromWallet } from "@/devnet/transfer";
import { checkOwnerSignature } from "@/devnet/verifier";
import { connectWallet, ownerOf, walletClient } from "@/devnet/wallets";
import { type OwnerKeyEnrolled, promoteNextKey, walletNameOf } from "@/onboarding/owner-key";
import { SYSTEM_PROGRAM } from "@/tokens";

const TEST_MESSAGE = "Rotation test: this key can sign. The message moves nothing.";

/// The bunker refuses an expiry more than seven days after the proposal. Six days leave room for
/// the difference between this clock and the chain's.
const PROPOSAL_SECONDS = 6n * 24n * 60n * 60n;

/// Connects the wallet `picked` beside the owner's wallet. The wallet that the page remembers stays
/// the owner's until the new key accepts.
export async function walletAsNewOwner(picked: UiWallet): Promise<OwnerSigner> {
  const { name } = picked;
  const wallet =
    getWallets()
      .get()
      .find((candidate) => candidate.name === name) ??
    fail({ kind: "wallet", reason: `${name} is not registered in this page.` });
  const feature: unknown = Reflect.get(wallet.features, "standard:connect");
  const connect: unknown =
    typeof feature === "object" && feature !== null ? Reflect.get(feature, "connect") : null;
  if (typeof connect !== "function")
    return fail({ kind: "wallet", reason: `${name} cannot connect.` });

  await Reflect.apply(connect, feature, []);
  const account =
    wallet.accounts[0] ?? fail({ kind: "wallet", reason: `${name} connected no account.` });

  return ownerOf({
    signer: null,
    account: { address: account.address, publicKey: account.publicKey },
    wallet: { name, features: picked.features },
  });
}

/// The post-quantum key in this browser's `next` slot, as a signer. Its key account is registered
/// first where it is missing, because the test message and the accept read it onchain.
export async function postQuantumNewOwner(enrolled: OwnerKeyEnrolled): Promise<OwnerSigner> {
  const owner = base58(enrolled.key.identity);
  if (!(await mlDsa44KeyRegistered(owner)))
    await serviceCall(() =>
      service.registerOwnerKey(OWNER_ML_DSA_44, owner, toBase64(enrolled.key.publicKey))
    );

  const name = await walletNameOf("next");
  const wallet =
    walletClient.wallet.getState().wallets.find((candidate) => candidate.name === name) ??
    fail({ kind: "wallet", reason: `${name} is not registered in this page.` });

  return walletAsNewOwner(wallet);
}

/// Asks the new key to sign a message, and checks the signature as the verifier checks an owner's.
/// The owner proposes a key that this page holds only after the key proves that it can sign.
export async function signRotationTestMessage(signer: OwnerSigner): Promise<void> {
  const signed = await signer.sign(TEST_MESSAGE);
  await checkOwnerSignature(signer, TEST_MESSAGE, signed, null);
}

/// Runs the `bunker/owner.propose` intent for `newOwner`, which expires six days after `now`, in
/// milliseconds. Returns the landed transaction's signature and the proposal that it stored.
export async function submitProposal(
  session: Session,
  newOwner: NewOwnerKey,
  now: number = Date.now()
): Promise<{ signature: string; proposal: OwnerProposal }> {
  const expiresAt = BigInt(Math.floor(now / 1000)) + PROPOSAL_SECONDS;
  const signature = await runAdminIntent(session, {
    interface: "bunker/owner.propose@^1",
    implementation: "bunker/bunker.owner.propose@^1",
    inputs: {
      vault: session.bunker.vault,
      owner: newOwner.address,
      ownerKind: String(newOwner.kind),
      expiresAt: String(expiresAt),
    },
  });
  const { bunker, vault } = session.bunker;

  return { signature, proposal: { vault, bunker, owner: newOwner, expiresAt } };
}

/// The page at the accept of `proposal`, which the new owner opens on any device.
export function acceptLink(proposal: OwnerProposal, base: string = location.href): string {
  const url = new URL(base);
  url.hash = `accept?${proposalQuery(proposal)}`;

  return url.toString();
}

/// The commitment that the bunker stores for `proposal` (`OwnerProposal::commitment` of
/// `sdp-intents-bunker-text`), with the bunker's `epoch` after the proposal.
export async function proposalCommitment(
  proposal: Pick<OwnerProposal, "bunker" | "owner" | "expiresAt">,
  epoch: Uint8Array
): Promise<Uint8Array> {
  return hash(
    Uint8Array.from([
      ...utf8("sdp-bunker/owner-proposal"),
      ...fromBase58(proposal.bunker),
      ...fromBase58(proposal.owner.address),
      proposal.owner.kind,
      ...u64le(proposal.expiresAt),
      ...epoch,
    ])
  );
}

/// The text that an ML-DSA-44 new owner signs (`bunker_accept_owner_text`).
export function acceptText(bunker: string, commitment: Uint8Array): string {
  return `accept ownership of bunker ${bunker}\n\nNetwork: Devnet\nProposal: ${base58(commitment)}`;
}

/// What the page knows of a proposal before the new owner accepts it.
export type ProposalStanding =
  | { kind: "pending"; previousOwner: NewOwnerKey; commitment: Uint8Array }
  | { kind: "expired" }
  | { kind: "notStored" };

/// Whether the bunker stores `proposal` and it has not expired at `now`, in milliseconds. Another
/// admin call or an accept moves the epoch, so the commitment then differs.
export async function proposalStanding(
  proposal: OwnerProposal,
  now: number = Date.now()
): Promise<ProposalStanding> {
  const state = await readOwnerRotation(proposal.bunker);
  const commitment = await proposalCommitment(proposal, state.epoch);
  const stored = commitment.every((byte, index) => byte === state.ownerProposal[index]);
  if (!stored) return { kind: "notStored" };
  if (BigInt(Math.floor(now / 1000)) >= proposal.expiresAt) return { kind: "expired" };

  return {
    kind: "pending",
    previousOwner: { address: state.owner, kind: state.ownerKind },
    commitment,
  };
}

/// `accept_owner` of `proposal` by the Ed25519 key, which signs and pays. The new owner's key
/// account lists the bunker after it.
async function ed25519Accept(
  proposal: OwnerProposal,
  previousOwner: NewOwnerKey
): Promise<Instruction> {
  const newOwner = proposal.owner.address;
  const [previousKey, newKey] = await Promise.all([
    ownerKeyAccount(previousOwner.kind, previousOwner.address),
    ownerKeyAccount(OWNER_ED25519, newOwner),
  ]);
  const data = [
    ...(await discriminator("accept_owner")),
    ...fromBase58(newOwner),
    OWNER_ED25519,
    ...u64le(proposal.expiresAt),
    0,
  ];

  return {
    program: BUNKER_PROGRAM,
    accounts: [
      { address: proposal.bunker, signer: false, writable: true },
      { address: newOwner, signer: true, writable: true },
      { address: previousKey, signer: false, writable: true },
      { address: newKey, signer: false, writable: true },
      { address: SYSTEM_PROGRAM, signer: false, writable: false },
      { address: newOwner, signer: true, writable: false },
      { address: BUNKER_PROGRAM, signer: false, writable: false },
    ],
    data: Uint8Array.from(data),
  };
}

/// Accepts `proposal` as `signer`, which must be the proposed key. Returns the accept's signature.
export async function acceptProposal(
  proposal: OwnerProposal,
  signer: OwnerSigner
): Promise<string> {
  if (signer.address !== proposal.owner.address || signer.kind !== proposal.owner.kind)
    return fail({
      kind: "wallet",
      reason: `${signer.wallet.name} holds another key than the proposed one.`,
    });

  const standing = await proposalStanding(proposal);
  if (standing.kind !== "pending")
    return fail({
      kind: "wallet",
      reason:
        standing.kind === "expired"
          ? "The proposal has expired. The current owner proposes the key again."
          : "The bunker holds no such proposal. Another admin change or an accept replaced it.",
    });

  if (proposal.owner.kind === OWNER_ED25519)
    return sendFromWallet(signer, [await ed25519Accept(proposal, standing.previousOwner)]);

  const text = acceptText(proposal.bunker, standing.commitment);
  const owner = proposal.owner.address;
  const { vault, expiresAt } = proposal;
  const prepared = await serviceCall(() =>
    service.prepareAcceptOwner(vault, owner, String(expiresAt))
  );
  if (prepared.text !== text)
    return fail({ kind: "wallet", reason: "The relay returned another accept text." });

  const checked = await checkOwnerSignature(signer, text, await signer.sign(text), null);
  const accepted = await serviceCall(() =>
    service.submitAcceptOwner(vault, owner, String(expiresAt), checked.signature)
  );

  return accepted.signature;
}

/// Connects the page as the new owner of `proposal`'s bunker. A post-quantum key moves from this
/// browser's `next` slot to its `current` one.
export async function connectAsNewOwner(
  proposal: OwnerProposal,
  signer: OwnerSigner
): Promise<Session> {
  const { name } = signer.wallet;
  const wallet = walletClient.wallet
    .getState()
    .wallets.find((candidate) => candidate.name === name);
  if (wallet === undefined)
    return fail({ kind: "wallet", reason: `${name} is not registered in this page.` });

  const owner = await connectWallet(wallet);
  if (owner.address !== proposal.owner.address)
    return fail({
      kind: "wallet",
      reason: `${name} connected another account than the new owner.`,
    });

  if (name === (await walletNameOf("next"))) await promoteNextKey();

  return { owner, bunker: await servedBunker(proposal.bunker) };
}
