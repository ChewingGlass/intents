// The notices of a preview about versions and builders, each a hint that no decision reads. This
// browser alone keeps the versions and the builder deploys that the owner last signed.

import { persisted } from "@intents/client/persisted";
import { diffHash } from "@intents/client/registry-links";
import type { HeldBackVersion, StepBuilder } from "@intents/client/service-types";
import { z } from "zod";

import { REGISTRY_URL } from "@/devnet/config";
import { durationText } from "@/devnet/version-age";

export interface VersionFacts {
  heldBack: readonly HeldBackVersion[];
  /// Each intent's implementation, such as `solana.org/system.token.transfer@1.0.0`.
  implementations: readonly string[];
  builders: readonly StepBuilder[];
}

export interface PreviewNotice {
  text: string;
  /// A page that shows more, such as the registry's diff of two versions.
  link: { href: string; label: string } | null;
}

const lastSigned = (document: string) =>
  persisted(`intents:signed-version:${document}`, z.string());

/// A builder program's deploy at the owner's last signature. A redeploy of the same bytes keeps
/// the hash and changes the slot, and both count as a change.
const SignedDeploySchema = z.object({ deploySlot: z.number(), executableHash: z.string() });

const lastSignedDeploy = (program: string) =>
  persisted(`intents:signed-builder:${program}`, SignedDeploySchema);

function named(implementation: string): { document: string; version: string } | null {
  const at = implementation.lastIndexOf("@");

  return at <= 0
    ? null
    : { document: implementation.slice(0, at), version: implementation.slice(at + 1) };
}

const documentOf = (implementation: string) => named(implementation)?.document ?? implementation;

/// The registry site's page of the changes between two versions of an implementation.
export const changesLink = (document: string, from: string, to: string): string =>
  `${REGISTRY_URL.replace(/\/$/, "")}/${diffHash({ kind: "implementation", id: document, versions: { from, to } })}`;

/// The registry counts a version's wait in seconds, so the notice states it exactly.
export const heldBackNotice = (held: HeldBackVersion): string =>
  `A newer version of ${held.document} exists. This bunker waits ${durationText(held.minimumSeconds)} before it uses a new version.`;

/// The notice of each implementation whose version differs from the one that the owner last signed.
/// An implementation that the owner never signed has no notice.
export function changedNotices(implementations: readonly string[]): PreviewNotice[] {
  return implementations.flatMap((implementation) => {
    const current = named(implementation);
    const last = current === null ? null : lastSigned(current.document).read();
    if (current === null || last === null || last === current.version) return [];

    return [
      {
        text: `${current.document} changed from ${last} to ${current.version} since you last signed it.`,
        link: { href: changesLink(current.document, last, current.version), label: "View changes" },
      },
    ];
  });
}

/// The notice of each builder program whose deploy differs from the one at the owner's last
/// signature. A builder that the owner never signed with has no notice.
export function redeployedNotices(builders: readonly StepBuilder[]): PreviewNotice[] {
  return builders.flatMap(({ implementation, builder }) => {
    const last = lastSignedDeploy(builder.program).read();
    const now = builder.deployment;
    if (last === null || now === null) return [];

    if (last.deploySlot === now.deploySlot && last.executableHash === now.executableHash) return [];

    return [
      {
        text: `The builder program of ${documentOf(implementation)} was redeployed since you last signed it.`,
        link: null,
      },
    ];
  });
}

/// Keeps the version of each implementation and the deploy of each builder that the owner just
/// signed.
export function rememberSigned(facts: Pick<VersionFacts, "implementations" | "builders">): void {
  for (const current of facts.implementations.map(named)) {
    if (current !== null) lastSigned(current.document).write(current.version);
  }

  for (const { builder } of facts.builders) {
    const { deployment } = builder;
    if (deployment === null) continue;

    lastSignedDeploy(builder.program).write({
      deploySlot: deployment.deploySlot,
      executableHash: deployment.executableHash,
    });
  }
}

/// Every notice of `facts`, each once.
export function versionNotices(facts: VersionFacts): PreviewNotice[] {
  const notices = [
    ...facts.heldBack.map((held) => ({ text: heldBackNotice(held), link: null })),
    ...changedNotices(facts.implementations),
    ...redeployedNotices(facts.builders),
  ];

  return notices.filter(
    (notice, position) => notices.findIndex((other) => other.text === notice.text) === position
  );
}
