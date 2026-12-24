// The notices of a preview about versions: a newer version that the scope's minimum version age
// holds back, and an implementation that runs another version than the owner last signed. This
// browser alone keeps the last signed version of each implementation.

import { persisted } from "@intents/client/persisted";
import type { HeldBackVersion } from "@intents/client/service-types";
import { z } from "zod";

import { durationText } from "@/devnet/version-age";

export interface VersionFacts {
  heldBack: readonly HeldBackVersion[];
  /// Each intent's implementation, such as `chewing.glass/intents.token.transfer@1.0.0`.
  implementations: readonly string[];
}

const lastSigned = (document: string) =>
  persisted(`intents:signed-version:${document}`, z.string());

function named(implementation: string): { document: string; version: string } | null {
  const at = implementation.lastIndexOf("@");

  return at <= 0
    ? null
    : { document: implementation.slice(0, at), version: implementation.slice(at + 1) };
}

/// The service estimates the wait at the cluster's measured slot time. Without an estimate, the
/// notice names the slots.
const waitOf = (held: HeldBackVersion): string =>
  held.estimatedMinimumSeconds === null
    ? `${held.minimumSlots} slots`
    : `about ${durationText(held.estimatedMinimumSeconds)}`;

export const heldBackNotice = (held: HeldBackVersion): string =>
  `A newer version of ${held.document} exists. This bunker waits ${waitOf(held)} before it uses a new version.`;

/// The notice of each implementation whose version differs from the one that the owner last signed.
/// An implementation that the owner never signed has no notice.
export function changedNotices(implementations: readonly string[]): string[] {
  return implementations.flatMap((implementation) => {
    const current = named(implementation);
    const last = current === null ? null : lastSigned(current.document).read();
    if (current === null || last === null || last === current.version) return [];

    return [
      `${current.document} changed from ${last} to ${current.version} since you last signed it.`,
    ];
  });
}

/// Keeps the version of each implementation that the owner just signed.
export function rememberSigned(implementations: readonly string[]): void {
  for (const current of implementations.map(named)) {
    if (current !== null) lastSigned(current.document).write(current.version);
  }
}

/// Every notice of `facts`, each once.
export const versionNotices = (facts: VersionFacts): string[] => [
  ...new Set([...facts.heldBack.map(heldBackNotice), ...changedNotices(facts.implementations)]),
];
