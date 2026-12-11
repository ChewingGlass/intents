// The owner's bunker on devnet. The owner's wallet signs texts, and the service's Kora relay sends
// the transaction of each one, so the page holds no key. Opening a bunker creates its account, the
// wallet lookup of its vault 0 that the service reads to find the owner of a vault, and the label
// "Vault 0" in that vault's own book. A one-time create key signs the open, and its public key
// names the bunker.

import { base58, fromBase58, fromBase64 } from "@sdp/intents-client/encoding";
import { signedFormWire } from "@sdp/intents-client/owner-signature";
import type { Bunker, RelayQuote, SignedOpen } from "@sdp/intents-client/service";
import { BUNKER_PROGRAM } from "@/data";
import { utf8 } from "@/devnet/bytes";
import { CLUSTER, service } from "@/devnet/config";
import type { CreateKey } from "@/devnet/create-key";
import { fail } from "@/devnet/errors";
import type { Instruction } from "@/devnet/legacy-message";
import { type OwnerSigner, signOwnerTextOfKind } from "@/devnet/owner";
import { REGISTRY } from "@/devnet/registry-labels";
import { sleep } from "@/devnet/rpc";
import { serviceCall } from "@/devnet/service-call";
import { sendFromWallet, transfer } from "@/devnet/transfer";
import {
  bunkerAddresses,
  programAddress,
  reviewOwnerAuthorization,
  reviewTransaction,
} from "@/devnet/verifier";
import { SYSTEM_PROGRAM } from "@/tokens";

const SLOT_HASHES = "SysvarS1otHashes111111111111111111111111111";
const REGISTRATION_POLL_MS = 500;
const REGISTRATION_ATTEMPTS = 40;

export type RelayedBunker = Bunker & { relay: RelayQuote };

/// The bunker at `bunker` and its vault, as the service reads them. The service's addresses must
/// equal the ones the page derives, and an open bunker must be the address of its own create key.
/// The service must run the relay that sends every text.
export async function servedBunker(bunker: string, vaultIndex = 0): Promise<RelayedBunker> {
  const [served, derived] = await Promise.all([
    serviceCall(() => service.bunker(bunker, vaultIndex)),
    bunkerAddresses({ bunker, vaultIndex }),
  ]);

  if (served.bunker !== derived.bunker || served.vault !== derived.vault) {
    fail({ kind: "wallet", reason: "The service names another vault than the bunker derives." });
  }

  if (
    served.createKey !== null &&
    (await bunkerAddresses({ createKey: served.createKey })).bunker !== bunker
  ) {
    fail({
      kind: "wallet",
      reason: "The service names a create key that does not open this bunker.",
    });
  }

  const { relay } = served;
  if (relay === undefined || relay === null)
    return fail({ kind: "wallet", reason: "The service runs no Kora relay, so no text can run." });

  return { ...served, relay };
}

/// Opens the bunker of `createKey` through the relay. Kora pays the rent of the accounts. The owner
/// signs the open text, the create key signs the open's transaction, and the relay sends it.
export async function openThroughRelay(
  owner: OwnerSigner,
  createKey: CreateKey
): Promise<RelayedBunker> {
  const { bunker, vault } = await bunkerAddresses({ createKey: createKey.address });
  const { relay, ...before } = await servedBunker(bunker);
  if (before.opened && before.walletRegistered) return { ...before, relay };

  const request = { createKey: createKey.address, owner: owner.address, feePayer: null };
  const asked = await serviceCall(() => service.createBunkerWallet({ ...request, open: null }));
  const open = await signedOpen(owner, createKey.address, vault, openTextOf(asked.openText));
  const answered = await serviceCall(() => service.createBunkerWallet({ ...request, open }));
  const transaction =
    answered.transaction ?? fail({ kind: "wallet", reason: "The relay sent no open to sign." });
  const reviewed = await reviewTransaction(fromBase64(transaction.messageBytes), {
    kind: "open",
    owner: owner.address,
    vault,
    cluster: CLUSTER,
    feePayer: relay.feePayer,
    createKey: createKey.address,
    ...open,
  });
  if (reviewed.signers.join() !== [relay.feePayer, createKey.address].join())
    fail({
      kind: "wallet",
      reason: "The open asks for other signers than the relay and the create key.",
    });

  const signature = base58(await createKey.sign(reviewed.message()));
  await serviceCall(() =>
    service.createBunkerWallet({
      ...request,
      open,
      createKeySigned: { messageBytes: transaction.messageBytes, signature },
    })
  );

  return registered(bunker);
}

function openTextOf(text: string | null): string {
  return text ?? fail({ kind: "wallet", reason: "The service names no open text." });
}

/// The owner's signature of the open text that the page renders. The service's text must be the
/// same, so a service cannot have the owner sign another text as an open. The open names the kind
/// that the verifier read from the owner's key account, not the wallet's.
async function signedOpen(
  owner: OwnerSigner,
  createKey: string,
  vault: string,
  served: string
): Promise<SignedOpen> {
  const review = await reviewOwnerAuthorization(
    { kind: "open", owner: owner.address, vault, cluster: CLUSTER, createKey },
    served
  );

  return signOwnerTextOfKind(owner, review, null);
}

/// One transaction that the owner's wallet signs and pays for. It opens the bunker of `createKey`
/// when one is given, and moves `lamports` into the vault.
export async function openFromWallet(
  owner: OwnerSigner,
  bunker: RelayedBunker,
  lamports: bigint,
  createKey: CreateKey | null
): Promise<RelayedBunker> {
  const payer = owner.address;
  const opening =
    createKey === null ? [] : [await openInstruction(payer, bunker, createKey, owner)];
  await sendFromWallet(owner, [...opening, transfer(payer, bunker.vault, lamports)], createKey);

  return registered(bunker.bunker);
}

async function registered(bunker: string): Promise<RelayedBunker> {
  for (let attempt = 0; attempt < REGISTRATION_ATTEMPTS; attempt++) {
    const served = await servedBunker(bunker);
    if (served.opened && served.walletRegistered) return served;

    await sleep(REGISTRATION_POLL_MS);
  }

  return fail({ kind: "notOnDevnet", reason: "The bunker's open has not appeared yet." });
}

/// The first 8 bytes of `sha256("global:<name>")`, as Anchor names an instruction.
export async function discriminator(name: string): Promise<Uint8Array> {
  const hash = await crypto.subtle.digest("SHA-256", Uint8Array.from(utf8(`global:${name}`)));

  return new Uint8Array(hash).slice(0, 8);
}

/// The `open` instruction, signed by the owner's wallet as the payer and by the create key. The
/// owner signs the open text that names the bunker and its vault 0.
async function openInstruction(
  payer: string,
  bunker: Bunker,
  createKey: CreateKey,
  owner: OwnerSigner
): Promise<Instruction> {
  const asked = await serviceCall(() =>
    service.createBunkerWallet({
      createKey: createKey.address,
      owner: owner.address,
      feePayer: payer,
      open: null,
    })
  );
  const open = await signedOpen(owner, createKey.address, bunker.vault, openTextOf(asked.openText));
  const lookup = await programAddress(BUNKER_PROGRAM, [utf8("wallet"), fromBase58(bunker.vault)]);

  return {
    program: BUNKER_PROGRAM,
    accounts: [
      { address: payer, signer: true, writable: true },
      { address: createKey.address, signer: true, writable: false },
      { address: bunker.bunker, signer: false, writable: true },
      { address: SYSTEM_PROGRAM, signer: false, writable: false },
      { address: SLOT_HASHES, signer: false, writable: false },
      { address: bunker.vault, signer: false, writable: false },
      { address: bunker.book, signer: false, writable: true },
      { address: REGISTRY, signer: false, writable: false },
      {
        address: await ownerKeyAccount(open.ownerKind, owner.address),
        signer: false,
        writable: true,
      },
      { address: lookup, signer: false, writable: true },
    ],
    data: Uint8Array.from([...(await discriminator("open")), ...openArgs(owner.address, open)]),
  };
}

/// The owner's key account, which lists the bunkers of the owner. An Ed25519 owner's first open
/// creates it.
export async function ownerKeyAccount(kind: number, owner: string): Promise<string> {
  return programAddress(BUNKER_PROGRAM, [
    utf8("owner-key"),
    Uint8Array.of(kind),
    fromBase58(owner),
  ]);
}

/// `OpenArgs`: the owner, its kind, then the envelope, the signature's kind and the signature, each
/// slice after its `u32` length.
export function openArgs(owner: string, open: SignedOpen): Uint8Array {
  const signature = fromBase58(open.signature);

  return Uint8Array.from([
    ...fromBase58(owner),
    open.ownerKind,
    ...lengthPrefixed(signedFormWire(open.signedForm)),
    open.ownerKind,
    ...lengthPrefixed(signature),
  ]);
}

function lengthPrefixed(bytes: Uint8Array): number[] {
  const length = new Uint8Array(4);
  new DataView(length.buffer).setUint32(0, bytes.length, true);

  return [...length, ...bytes];
}
