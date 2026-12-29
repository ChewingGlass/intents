// The scope actions as a short list for a person who does not type: each one writes its first words
// in the scope page's bar. The goals that are not possible yet follow, each with its reason.

import type { Action } from "@intents/command/model/actions";
import { capitalized } from "@intents/command/model/inputs";
import { RiAddLine } from "@remixicon/react";
import { Collapsible } from "@solana/ui/collapsible";
import { Suggestion } from "@solana/ui/suggestion";
import { type MouseEvent, useState } from "react";

import { NOT_POSSIBLE, notPossibleFor } from "@/model/not-possible";

/// The ideas that show before "More".
const SHOWN_IDEAS = 8;

/// The phrase with each blank as "…", such as "Allow everything from …".
export const ideaTitle = (action: Action): string =>
  capitalized(
    [
      action.phrase.verb,
      ...action.phrase.steps.map((step) => (step.kind === "word" ? (step.words[0] ?? "") : "…")),
    ]
      .filter((part) => part !== "")
      .join(" ")
  );

/// The stories first: they state a goal in one step, where the other scope actions set one value.
const isStory = (action: Action) => action.id.includes("/scope.story.");

export function ScopeIdeas(props: { actions: Action[]; onStart: (action: Action) => void }) {
  const [more, setMore] = useState(false);
  const ideas = [...props.actions.filter(isStory), ...props.actions.filter((a) => !isStory(a))];
  const keepFocus = (event: MouseEvent) => event.preventDefault();
  const shown = more ? ideas : ideas.slice(0, SHOWN_IDEAS);

  return (
    <div className="flex flex-col gap-xs">
      <Suggestion.Root aria-label="Ideas">
        {shown.map((action) => (
          <Suggestion.Item
            key={action.id}
            onMouseDown={keepFocus}
            onClick={() => props.onStart(action)}
          >
            {ideaTitle(action)}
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
