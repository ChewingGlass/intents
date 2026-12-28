// The story box's command context, and the story that its text states with each blank resolved.
// The command engine parses and suggests the stories as it does any action.

import { choicesFor, resolvedValue } from "@intents/command/choices";
import type { CommandContext } from "@intents/command/context";
import { NO_LOOKUPS } from "@intents/command/lookups";
import { slotsOf } from "@intents/command/model/actions";
import type { NamedValue } from "@intents/command/model/named-values";
import type { Offered } from "@intents/command/model/offered";
import type { CommandWallet } from "@intents/command/model/wallet";
import { parse } from "@intents/command/parse";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { wordsOf } from "@intents/command/words";

import { STORY_IDS, type StoryId, storyDefinition, storyOf } from "@/model/story-definitions";
import type { StoryValues } from "@/model/story-edits";

/// The context of the story box. `lists` are the registry's token lists, which name tokens.
export function storyContext<Wallet extends CommandWallet>(
  wallet: Wallet,
  named: ReadonlyMap<string, readonly NamedValue[]>,
  lists: Offered["lists"],
  stories: readonly StoryId[] = STORY_IDS
): CommandContext<Wallet> {
  const definitions = stories.map(storyDefinition);

  return {
    wallet,
    offered: {
      definitions: new Map(definitions.map((definition) => [definition.id, definition])),
      implementations: new Map(),
      lists,
      organizations: [],
      named,
    },
    scope: { kind: "wallet" },
    matches: new Map(),
    fits: new Map(),
    quotes: NO_QUOTES,
    lookups: NO_LOOKUPS,
    probes: NO_PROBES,
    recent: [],
  };
}

export interface ParsedStory {
  story: StoryId;
  values: StoryValues;
}

/// The story that `text` states, with each blank resolved to the value that it names, or `null`.
export function parsedStory(text: string, context: CommandContext): ParsedStory | null {
  const parsed = parse(wordsOf(text), context);
  const story = parsed.action === null ? null : storyOf(parsed.action.id);
  if (parsed.action === null || story === null) return null;

  const { action, acting } = parsed;
  const slot = { context, action, values: parsed.values, acting };
  const values = Object.fromEntries(
    slotsOf(action).flatMap((step) => {
      const typed = parsed.values[step.key];

      return typed === undefined ? [] : [[step.key, resolvedValue(choicesFor(step, slot), typed)]];
    })
  );

  return { story, values };
}
