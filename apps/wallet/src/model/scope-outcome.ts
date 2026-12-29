// What a signed text does to the bunker's own scope, judged from the state that it leaves. A change
// is `reversible` when a later text of this bunker can undo it, `oneWay` when it cannot, and
// `stranding` when the bunker could never move value out of its vault again (`STRANDING` below). A
// change that this file does not know is refused as `stranding`, because nothing shows that it is safe.

import type { IntentRequest } from "@intents/command/fill/prepare";

import { SCOPE_LOCKS } from "@/devnet/scope";
import type { Catalog } from "@/model/publisher-catalog";
import { addsContacts, type ListChange, listChange, payoutReach } from "@/model/scope-reach";
import { applyText, type OwnScope, type ScopeState, type Tightening } from "@/model/scope-state";
import type { HeldScope, Reach } from "@/model/send-limits";

/// What the wallet read before the text: the own scope, the book, and the entries of each scope that
/// the bunker follows now or that the text makes it follow, when the wallet could read them.
export interface ScopeBefore {
  own: OwnScope;
  state: ScopeState;
  contacts: readonly string[];
  followed: ReadonlyMap<string, HeldScope>;
}

/// Control of what the bunker can do moves to another address.
export interface Handover {
  kind: "authority" | "follow";
  address: string;
}

/// One thing that the bunker can still do after the change, such as `Can still send: yes`.
export interface StillLine {
  label: string;
  answer: string;
}

export type ScopeOutcome =
  | { kind: "reversible"; still: StillLine[] }
  | { kind: "oneWay"; lost: string[]; still: StillLine[]; handovers: Handover[] }
  | { kind: "stranding"; reason: string };

export type OneWayOutcome = Extract<ScopeOutcome, { kind: "oneWay" }>;

const LOST = {
  allowMore: "Allow more than its list allows now, or remove a limit.",
  anyChange: "Change its list in any way.",
  authority: "Change its own list. Only the address that gets control can.",
  followed: "Do anything that the followed list does not allow, withdrawals included.",
  unfollow: "Stop following that list, unless that list allows it.",
} as const;

function tighteningLost(tightening: Tightening): string {
  switch (tightening.kind) {
    case "allowRemoved":
      return `Allow ${tightening.rule} again.`;
    case "restrictionAdded":
      return `Remove the restriction ${tightening.entry}.`;
    case "guardAdded":
      return "Remove the spending cap.";
    case "guardChanged":
      return "Raise or remove the spending cap.";
    case "delayRaised":
      return "Shorten the wait before a change that allows more.";
    default:
      return tightening satisfies never;
  }
}

const REACH_WORDS: Record<Reach, string> = {
  anyone: "yes, to anyone",
  limited: "yes, within its limits",
  contacts: "only to its contacts",
  none: "no",
};

const CHANGE_WORDS: Record<ListChange, string> = {
  any: "yes",
  lessOnly: "only to allow less",
  none: "no",
};

const CHANGE_RANK: Record<ListChange, number> = { none: 0, lessOnly: 1, any: 2 };

/// The stranding definition: no action that the bunker's own scope permits can pay out of its vault,
/// and the bunker can no longer loosen its list. A followed scope or another controller decides the
/// future instead, so neither strands.
function strandingReason(
  before: ScopeBefore,
  after: ScopeState,
  contacts: readonly string[],
  catalog: Catalog
): string | null {
  const { vault } = before.own;
  if (after.follows !== null || after.authority !== vault) return null;
  if (listChange(after, after, catalog, vault) === "any") return null;

  const usable = contacts.length > 0 || addsContacts(after, catalog);
  if (payoutReach(after, catalog, usable) !== "none") return null;

  return payoutReach(after, catalog, true) === "none"
    ? "After this change no action that this bunker's list allows could move its funds out, and the list could never change to allow one. The funds would stay in the vault for ever."
    : "After this change every send must go to a contact, this bunker has no contacts, and it could never add one or change its list. The funds would stay in the vault for ever.";
}

/// The scope whose entries check what the bunker does under `state`, or `null` when the wallet could
/// not read the followed scope.
const governingOf = (state: ScopeState, before: ScopeBefore): HeldScope | null =>
  state.follows === null ? state : (before.followed.get(state.follows) ?? null);

function stillLines(
  before: ScopeBefore,
  after: ScopeState,
  contacts: readonly string[],
  catalog: Catalog
): StillLine[] {
  const governing = governingOf(after, before);
  const { vault } = before.own;
  const usable = governing !== null && (contacts.length > 0 || addsContacts(governing, catalog));
  const send =
    governing === null
      ? "as the followed list allows"
      : REACH_WORDS[payoutReach(governing, catalog, usable)];
  const change =
    after.authority !== vault
      ? "no. Only the address that gets control can."
      : governing === null
        ? "only as the followed list allows"
        : CHANGE_WORDS[listChange(after, governing, catalog, vault)];

  return [
    { label: "Can still send", answer: send },
    { label: "Can still change its list", answer: change },
  ];
}

const tighter = (after: ScopeState, before: ScopeState): boolean =>
  SCOPE_LOCKS.indexOf(after.lock) > SCOPE_LOCKS.indexOf(before.lock);

/// Classifies the text of `intents` for the bunker of `before`, or answers `null` when the text does
/// not change its scope, its guard, or its book.
export function classifyScopeText(
  before: ScopeBefore,
  intents: readonly IntentRequest[],
  catalog: Catalog
): ScopeOutcome | null {
  const applied = applyText(before.state, before.contacts, intents, before.own);
  if (!applied.changes) return null;

  const [unknown] = applied.unknown;
  if (unknown !== undefined)
    return {
      kind: "stranding",
      reason: `The wallet does not know what ${unknown} does to this bunker's list, so it does not sign it.`,
    };

  const after = applied.state;
  const stranded = strandingReason(before, after, applied.contacts, catalog);
  if (stranded !== null) return { kind: "stranding", reason: stranded };

  const { vault } = before.own;
  const changeOf = (state: ScopeState, unread: ListChange) => {
    const governing = governingOf(state, before);

    return governing === null ? unread : listChange(state, governing, catalog, vault);
  };
  const changeBefore = changeOf(before.state, "any");
  const changeAfter = changeOf(after, "none");
  const handovers: Handover[] = [
    ...(applied.authority !== null &&
    applied.authority !== before.state.authority &&
    applied.authority !== vault
      ? [{ kind: "authority" as const, address: applied.authority }]
      : []),
    ...(applied.follows !== null && applied.follows !== before.state.follows
      ? [{ kind: "follow" as const, address: applied.follows }]
      : []),
  ];
  const lost = [
    ...(tighter(after, before.state)
      ? [after.lock === "frozen" ? LOST.anyChange : LOST.allowMore]
      : []),
    ...handovers.flatMap((handover) =>
      handover.kind === "authority" ? [LOST.authority] : [LOST.followed, LOST.unfollow]
    ),
    ...(handovers.length === 0 && CHANGE_RANK[changeAfter] < CHANGE_RANK[changeBefore]
      ? [changeAfter === "none" ? LOST.anyChange : LOST.allowMore]
      : []),
    ...(changeAfter === "any" ? [] : applied.tightenings.map(tighteningLost)),
  ];
  const still = stillLines(before, after, applied.contacts, catalog);

  return lost.length === 0
    ? { kind: "reversible", still }
    : { kind: "oneWay", lost: [...new Set(lost)], still, handovers };
}
