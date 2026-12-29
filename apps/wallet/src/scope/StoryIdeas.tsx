// The stories as a short list for a person who does not type: each one writes its first words in
// the story box. The goals that are not possible yet follow, each with its reason.

import type { CommandContext } from "@intents/command/context";
import { actionsIn } from "@intents/command/model/actions";
import { commandAt } from "@intents/command/parse";
import { RiAddLine } from "@remixicon/react";
import { Collapsible } from "@solana/ui/collapsible";
import { Suggestion } from "@solana/ui/suggestion";
import { type MouseEvent, useState } from "react";

import { storyOf, storyTitle, UNAVAILABLE_STORIES } from "@/model/story-definitions";

/// The ideas that a phone shows before "More". Wider screens show every idea.
const PHONE_IDEAS = 4;

export function StoryIdeas(props: { context: CommandContext; onStart: (text: string) => void }) {
  const [more, setMore] = useState(false);
  const ideas = actionsIn(props.context.offered, "wallet").flatMap((action) => {
    const story = storyOf(action.id);

    return story === null ? [] : [{ action, story }];
  });
  const keepFocus = (event: MouseEvent) => event.preventDefault();

  return (
    <div className="flex flex-col gap-xs">
      <Suggestion.Root aria-label="Ideas">
        {ideas.map(({ action, story }, index) => (
          <Suggestion.Item
            key={action.id}
            className={!more && index >= PHONE_IDEAS ? "max-md:hidden" : undefined}
            onMouseDown={keepFocus}
            onClick={() => props.onStart(commandAt(action).text)}
          >
            {storyTitle(story)}
          </Suggestion.Item>
        ))}
        {ideas.length > PHONE_IDEAS && (
          <Suggestion.Item
            icon={more ? undefined : <RiAddLine aria-hidden />}
            aria-expanded={more}
            className="text-subtle md:hidden"
            onMouseDown={keepFocus}
            onClick={() => setMore(!more)}
          >
            {more ? "Fewer" : `More (${ideas.length - PHONE_IDEAS})`}
          </Suggestion.Item>
        )}
      </Suggestion.Root>
      <Collapsible.Root>
        <Collapsible.Trigger>Not possible yet</Collapsible.Trigger>
        <Collapsible.Panel>
          <ul aria-label="Not possible yet" className="flex flex-col gap-2xs pt-xs">
            {UNAVAILABLE_STORIES.map((story) => (
              <li key={story.title} className="type-body-xs text-subtle">
                <span className="text-strong">{story.title}.</span> {story.reason}
              </li>
            ))}
          </ul>
        </Collapsible.Panel>
      </Collapsible.Root>
    </div>
  );
}
