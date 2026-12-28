// The stricter of the restrictions of two versions of one implementation, such as the version that a
// plan uses and the newest one. A tightening in the newest version applies at once, and a loosening
// waits until the plan uses that version.

import type { CountryCode, RestrictionAnswer, Restrictions, StatedRestrictions } from "#/service";

/// Yes wins over unknown, and unknown wins over no, because an unknown answer can be yes.
function stricterAnswer(left: RestrictionAnswer, right: RestrictionAnswer): RestrictionAnswer {
  if (left === true || right === true) return true;
  if (left === null || right === null) return null;
  return false;
}

function union(left: CountryCode[], right: CountryCode[]): CountryCode[] {
  return [...new Set([...left, ...right])].sort();
}

function laterDay(left: string | undefined, right: string | undefined): string | undefined {
  if (left === undefined) return right;
  if (right === undefined) return left;
  return left > right ? left : right;
}

function stricterStated(left: StatedRestrictions, right: StatedRestrictions): StatedRestrictions {
  const termsUrl = right.termsUrl ?? left.termsUrl;
  const reviewedAt = laterDay(left.reviewedAt, right.reviewedAt);

  return {
    prohibited: union(left.prohibited, right.prohibited),
    qualifiedOnly: union(left.qualifiedOnly, right.qualifiedOnly),
    requiresKyc: stricterAnswer(left.requiresKyc, right.requiresKyc),
    requiresKyb: stricterAnswer(left.requiresKyb, right.requiresKyb),
    geographicallyRestricted: stricterAnswer(
      left.geographicallyRestricted,
      right.geographicallyRestricted
    ),
    protocolScreens: stricterAnswer(left.protocolScreens, right.protocolScreens),
    ...(termsUrl === undefined ? {} : { termsUrl }),
    ...(reviewedAt === undefined ? {} : { reviewedAt }),
  };
}

/// `"notStated"` with stated restrictions keeps the stated ones, so the result is never "no
/// restrictions" by default. The terms URL of `right` wins when both state one.
export function stricterRestrictions(left: Restrictions, right: Restrictions): Restrictions {
  if (left === "notStated") return right;
  if (right === "notStated") return left;
  return stricterStated(left, right);
}
