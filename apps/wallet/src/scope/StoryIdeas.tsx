// The stories as a short list for a person who does not type: each one writes its first words in
// the story box. The goals that are not possible yet follow, each with its reason.

import type { CommandContext } from "@intents/command/context";
import { actionsIn } from "@intents/command/model/actions";
import { commandAt } from "@intents/command/parse";
import { Collapsible } from "@solana/ui/collapsible";
import { Suggestion } from "@solana/ui/suggestion";

import { storyOf, storyTitle, UNAVAILABLE_STORIES } from "@/model/story-definitions";

export function StoryIdeas(props: { context: CommandContext; onStart: (text: string) => void }) {
  const actions = actionsIn(props.context.offered, "wallet");

  return (
    <div className="flex flex-col gap-xs">
      <Suggestion.Root aria-label="Ideas">
        {actions.flatMap((action) => {
          const story = storyOf(action.id);

          return story === null
            ? []
            : [
                <Suggestion.Item
                  key={action.id}
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => props.onStart(commandAt(action).text)}
                >
                  {storyTitle(story)}
                </Suggestion.Item>,
              ];
        })}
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
