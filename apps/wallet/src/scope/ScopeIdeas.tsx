// The scope actions as a short list for a person who does not type: each one writes its first words
// in the scope page's bar. The goals that are not possible yet follow, each with its reason.

import type { CommandContext } from "@intents/command/context";
import type { Action } from "@intents/command/model/actions";
import { capitalized } from "@intents/command/model/inputs";
import { commandAt, type Placement } from "@intents/command/parse";
import { RiAddLine } from "@remixicon/react";
import { Collapsible } from "@solana/ui/collapsible";
import { Suggestion } from "@solana/ui/suggestion";
import { type MouseEvent, useState } from "react";

import { MAKE_LABELS_WAIT } from "@/devnet/label-delay";
import { NOT_POSSIBLE, notPossibleFor } from "@/model/not-possible";
import { SEND_TO_LABELED } from "@/model/scope-state";
import { LABELED_ONLY, LIMIT_SENDS, ONLY_SENDS, placementOf, type ScopeCommand } from "./commands";

/// The ideas that show before "More".
const SHOWN_IDEAS = 8;

/// The phrase with each blank as "…", such as "Allow everything from …". Blanks side by side read
/// as one.
export const ideaTitle = (action: Action): string =>
  capitalized(
    [
      action.phrase.verb,
      ...action.phrase.steps.map((step) => (step.kind === "word" ? (step.words[0] ?? "") : "…")),
    ]
      .filter((part) => part !== "")
      .join(" ")
      .replace(/…(\s+…)+/g, "…")
  );

/// A written command as a chip says it: without quotes, with "…" where a blank stays, and with
/// "and" before the last item of a list. The bar parses only commas, so the written command keeps them.
const placedTitle = (placement: Placement): string => {
  const text = placement.text.replaceAll('"', "").replace(/, ([^,]*)$/, " and $1");
  return capitalized(/\s$/.test(text) ? `${text.trim()} …` : text.trim());
};

/// The goals that a new owner most likely wants come first, as the Overview features Send and
/// Stake. The changes that no later text can undo come last. This is product curation: each chip's
/// words come from its action's display.
const FIRST: readonly string[] = [
  "solana.org/scope.story.allowPublisher",
  ...SEND_TO_LABELED.map((id) => `solana.org/${id}`),
  "solana.org/scope.story.limitSend",
  "solana.org/guard.limitOutflow",
  "solana.org/guard.delayAction",
  "solana.org/scope.story.onlyActions",
  "solana.org/scope.story.blockAction",
];
const LAST: readonly string[] = [
  "solana.org/scope.story.allowLessOnly",
  "solana.org/scope.story.freeze",
  "solana.org/scope.setLock",
  "solana.org/scope.setAuthority",
  "solana.org/scope.follow",
];

/// The steps that a story or the wallet takes for the owner, such as the guard counter that a
/// spending cap starts. They stay in the bar for a person who types them.
const PLUMBING: ReadonlySet<string> = new Set([
  "solana.org/guard.register",
  "solana.org/guard.schedule",
  "solana.org/scope.addGuard",
  "solana.org/scope.removeGuard",
  "solana.org/scope.widen",
  "solana.org/scope.narrow",
]);

const placeOf = (action: Action) => {
  const first = FIRST.indexOf(action.id);
  const last = LAST.indexOf(action.id);
  return first !== -1 ? first - FIRST.length : last !== -1 ? 1 + last : 0;
};

/// The actions in the order above. The sort is stable, so the others keep the bar's rank.
const ordered = (actions: readonly Action[]) =>
  [...actions].sort((one, other) => placeOf(one) - placeOf(other));

/// The ideas that start with the groups of sends, as the sections do, so the bunker can still change
/// what it allows after "only allow sends".
const IDEA_COMMANDS: Readonly<Record<string, readonly ScopeCommand[]>> = {
  "solana.org/scope.story.onlyActions": ONLY_SENDS,
  ...Object.fromEntries(SEND_TO_LABELED.map((id) => [`solana.org/${id}`, LABELED_ONLY])),
  "solana.org/scope.story.limitSend": LIMIT_SENDS,
};

export function ScopeIdeas(props: {
  actions: Action[];
  onPlace: (placement: Placement) => void;
  context: CommandContext;
}) {
  const [more, setMore] = useState(false);
  const goals = props.actions.filter((action) => !PLUMBING.has(action.id));
  const ideas = ordered(goals).flatMap((action) => {
    const request = IDEA_COMMANDS[action.id];
    const placed = request === undefined ? null : placementOf(request, props.context);
    const idea = {
      key: action.id,
      placement: placed ?? commandAt(action, props.context.offered),
      title: placed === null ? ideaTitle(action) : placedTitle(placed),
    };
    const labelsWait = placementOf(MAKE_LABELS_WAIT, props.context);
    // The labeled-only limit holds only while a new label waits, so the delay on labels follows it.
    return action.id === `solana.org/${SEND_TO_LABELED[0]}` && labelsWait !== null
      ? [idea, { key: "labels-wait", placement: labelsWait, title: "Make new labels wait" }]
      : [idea];
  });
  const keepFocus = (event: MouseEvent) => event.preventDefault();
  const shown = more ? ideas : ideas.slice(0, SHOWN_IDEAS);

  return (
    <div className="flex flex-col gap-xs">
      <Suggestion.Root aria-label="Ideas">
        {shown.map((idea) => (
          <Suggestion.Item
            key={idea.key}
            onMouseDown={keepFocus}
            onClick={() => props.onPlace(idea.placement)}
          >
            {idea.title}
          </Suggestion.Item>
        ))}
        {ideas.length > SHOWN_IDEAS && (
          <Suggestion.Item
            icon={more ? undefined : <RiAddLine aria-hidden />}
            aria-expanded={more}
            className="text-subtle"
            onMouseDown={keepFocus}
            onClick={() => setMore(!more)}
          >
            {more ? "Fewer" : `More (${ideas.length - SHOWN_IDEAS})`}
          </Suggestion.Item>
        )}
      </Suggestion.Root>
      <Collapsible.Root>
        <Collapsible.Trigger>Not possible yet</Collapsible.Trigger>
        <Collapsible.Panel>
          <ul aria-label="Not possible yet" className="flex flex-col gap-2xs pt-xs">
            {NOT_POSSIBLE.map((goal) => (
              <li key={goal.title} className="type-body-xs text-subtle">
                <span className="text-strong">{goal.title}.</span> {goal.reason}
              </li>
            ))}
          </ul>
        </Collapsible.Panel>
      </Collapsible.Root>
    </div>
  );
}

/// The goals that are not possible yet that `text` names.
export function NotPossibleYet(props: { text: string }) {
  return notPossibleFor(props.text).map((goal) => (
    <p key={goal.title} role="status" className="type-body-xs text-subtle">
      Not possible yet: {goal.title.toLowerCase()}. {goal.reason}
    </p>
  ));
}
