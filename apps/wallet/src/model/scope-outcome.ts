// What a signed text does to the bunker's own scope, judged from the state that it leaves. A change
// is `reversible` when a later text of this bunker can undo it, `oneWay` when it cannot, and
// `stranding` when the bunker could never move value out of its vault again (`STRANDING` below). A
// change that this file does not know is refused as `stranding`, because nothing shows that it is safe.

import type { IntentRequest } from "@intents/command/fill/prepare";

import { SCOPE_LOCKS } from "@/devnet/scope";
import type { Catalog } from "@/model/publisher-catalog";
import { type BookEntry, recipientsOf } from "@/model/recipients";
import {
  ANY_LABEL,
  addsLabels,
  type LabelsUsable,
  type LimitedInput,
  type ListChange,
  listChange,
  payoutReach,
} from "@/model/scope-reach";
import { applyText, type OwnScope, type ScopeState, type Tightening } from "@/model/scope-state";
import type { HeldScope, Reach } from "@/model/send-limits";

/// What the wallet read before the text: the own scope, the book, and the entries of each scope that
/// the bunker follows now or that the text makes it follow, when the wallet could read them.
export interface ScopeBefore {
  own: OwnScope;
  state: ScopeState;
  book: readonly BookEntry[];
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
  allowMore: "Allow more than its scope allows now, or remove a limit.",
  anyChange: "Change its scope in any way.",
  authority: "Change its own scope. Only the address that gets control can.",
  followed: "Do anything that the followed scope does not allow, withdrawals included.",
  unfollow: "Stop following that scope, unless that scope allows it.",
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
  labeled: "only to its labeled addresses",
  none: "no",
};

const CHANGE_WORDS: Record<ListChange, string> = {
  any: "yes",
  lessOnly: "only to allow less",
  none: "no",
};

const CHANGE_RANK: Record<ListChange, number> = { none: 0, lessOnly: 1, any: 2 };

/// The addresses of `book` that a label book limit of `kind` on `input` admits: recipients of the
/// kind for the recipient, the vault when its own entry has the kind for the sender, and any entry
/// of the kind for another input.
function admitted(book: readonly BookEntry[], kind: string, input: LimitedInput, own: OwnScope) {
  const ofKind = (entry: BookEntry) => entry.kind === kind;

  switch (input) {
    case "recipient":
      return recipientsOf(book, kind, own);
    case "sender":
      return book
        .filter((entry) => entry.address === own.vault && ofKind(entry))
        .map(() => own.vault);
    case "other":
      return book.filter(ofKind).map(({ address }) => address);
    default:
      return input satisfies never;
  }
}

/// Whether a label book limit of `kind` can hold under `governing`: the book admits an address, the
/// fixed one when an `==` limit fixes one, or the bunker can add a label.
const labelsUsable =
  (book: readonly BookEntry[], before: ScopeBefore, governing: HeldScope, catalog: Catalog) =>
  (kind: string, input: LimitedInput, fixed: string | null): boolean => {
    const candidates = admitted(book, kind, input, before.own);
    const held = fixed === null ? candidates.length > 0 : candidates.includes(fixed);

    return held || addsLabels(governing, catalog);
  };

/// The stranding definition: no action that the bunker's own scope permits can pay out of its vault,
/// and the bunker can no longer loosen its scope. A followed scope or another controller decides the
/// future instead, so neither strands.
function strandingReason(
  before: ScopeBefore,
  after: ScopeState,
  book: readonly BookEntry[],
  catalog: Catalog
): string | null {
  const { vault } = before.own;
  if (after.follows !== null || after.authority !== vault) return null;
  if (listChange(after, after, catalog, vault) === "any") return null;

  if (payoutReach(after, catalog, labelsUsable(book, before, after, catalog)) !== "none")
    return null;

  return payoutReach(after, catalog, ANY_LABEL) === "none"
    ? "After this change no action that this bunker's scope allows could move its funds out, and the scope could never change to allow one. The funds would stay in the vault for ever."
    : "After this change every send must go to a labeled address, this bunker has no labeled addresses, and it could never label one or change its scope. The funds would stay in the vault for ever.";
}

/// The scope whose entries check what the bunker does under `state`, or `null` when the wallet could
/// not read the followed scope.
const governingOf = (state: ScopeState, before: ScopeBefore): HeldScope | null =>
  state.follows === null ? state : (before.followed.get(state.follows) ?? null);

function stillLines(
  before: ScopeBefore,
  after: ScopeState,
  book: readonly BookEntry[],
  catalog: Catalog
): StillLine[] {
  const governing = governingOf(after, before);
  const { vault } = before.own;
  const usable: LabelsUsable | null =
    governing === null ? null : labelsUsable(book, before, governing, catalog);
  const send =
    governing === null || usable === null
      ? "as the followed scope allows"
      : REACH_WORDS[payoutReach(governing, catalog, usable)];
  const change =
    after.authority !== vault
      ? "no"
      : after.follows !== null || governing === null
        ? "only as the followed scope allows"
        : CHANGE_WORDS[listChange(after, governing, catalog, vault)];

  return [
    { label: "Can still send", answer: send },
    { label: "Can still change its scope", answer: change },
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
  const applied = applyText(before.state, before.book, intents, before.own);
  if (!applied.changes) return null;

  const [unknown] = applied.unknown;
  if (unknown !== undefined)
    return {
      kind: "stranding",
      reason: `The wallet does not know what ${unknown} does to this bunker's scope, so it does not sign it.`,
    };

  const after = applied.state;
  const stranded = strandingReason(before, after, applied.book, catalog);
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
  const still = stillLines(before, after, applied.book, catalog);

  return lost.length === 0
    ? { kind: "reversible", still }
    : { kind: "oneWay", lost: [...new Set(lost)], still, handovers };
}
