// What the command bar says about the bunker's scope: the publisher of an action that the scope
// does not allow, with one tap to allow it, and the question when two allowed publishers offer the
// same words.

import type { CommandContext } from "@intents/command/context";
import { type Action, organizationOf, sharingVerb } from "@intents/command/model/actions";
import { parse } from "@intents/command/parse";
import { hintAt } from "@intents/command/suggest";
import { wordsOf } from "@intents/command/words";
import { Button } from "@solana/ui/button";
import { useQuery } from "@tanstack/react-query";

import type { WalletState } from "@/data";
import { requestAllow } from "@/devnet/allow-request";
import { blockedOffer } from "@/devnet/offered";
import { asksPick, savePick, usePicks } from "@/devnet/publisher-picks";

const SCOPE_HASH = "#scope";

/// The action that `text` names among the actions that the scope does not allow, and the
/// publishers that offer it.
function useBlockedAction(text: string, context: CommandContext<WalletState>, enabled: boolean) {
  const allowed = new Set(context.offered.implementations.keys());
  const denies = context.wallet.scopeDenies ?? [];
  const read = useQuery({
    queryKey: ["blocked-offer", context.wallet.vault, [...allowed].sort(), denies],
    queryFn: () => blockedOffer(allowed, denies, context.wallet.vault),
    enabled,
    staleTime: 60_000,
  });
  if (!enabled || read.data === undefined)
    return { reading: enabled && read.isPending, found: null };

  const blocked = { ...context, offered: read.data.offered };
  const action = parse(wordsOf(text), blocked).action;
  const publishers = action === null ? [] : (read.data.publishers.get(action.id) ?? []);

  const denied = action !== null && read.data.denied.has(action.id);

  return { reading: false, found: action === null ? null : { action, publishers, denied } };
}

const allow = (publisher: string) => {
  requestAllow(`org:${publisher}`);
  location.hash = SCOPE_HASH;
};

/// For a command that matches no allowed action: the publisher of the action that it names, with
/// the button that opens the confirmation to allow it, or that no action matches.
export function NotAllowedHint(props: { text: string; context: CommandContext<WalletState> }) {
  const { text, context } = props;
  const typed = text.trim() !== "";
  const starts = typed && hintAt(text, text.length, context).items.length > 0;
  const { reading, found } = useBlockedAction(text, context, typed && !starts);
  if (!typed || starts || reading) return null;

  if (found === null)
    return (
      <p role="status" className="type-body-xs text-subtle">
        No action matches this.
      </p>
    );

  const [publisher] = found.publishers;
  const title = found.action.phrase.verb;
  if (found.denied)
    return (
      <p role="status" className="type-body-xs text-subtle wrap-anywhere">
        Your bunker blocks “{title}”. Remove the block on the scope page to use it.
      </p>
    );

  return (
    <div role="status" className="flex flex-wrap items-center gap-xs type-body-xs text-subtle">
      <span className="min-w-0 wrap-anywhere">
        “{title}” comes from {found.publishers.join(" and ")}, which your bunker does not allow.
      </span>
      {publisher !== undefined && (
        <Button size="xs" variant="secondary" onClick={() => allow(publisher)}>
          Allow {publisher}
        </Button>
      )}
    </div>
  );
}

/// When two allowed publishers offer the action's words and the person has not picked one, asks
/// which one this bunker uses. The pick is kept in this browser.
export function PublisherTie(props: { action: Action; context: CommandContext<WalletState> }) {
  const { action, context } = props;
  const picks = usePicks(context.wallet.vault);
  const tied = [
    ...new Set(
      sharingVerb(action, context.offered, context.scope.kind).map((one) => organizationOf(one.id))
    ),
  ];
  if (!asksPick(picks, tied)) return null;

  return (
    <fieldset aria-label="Pick a publisher" className="flex flex-col gap-2xs border-0 p-0">
      <p className="type-body-xs text-subtle">
        {tied.join(" and ")} both offer “{action.phrase.verb}”. Which one should this bunker use?
      </p>
      <div className="flex flex-wrap gap-2xs">
        {tied.map((publisher) => (
          <Button
            key={publisher}
            size="xs"
            variant="secondary"
            onClick={() => savePick(context.wallet.vault, publisher, tied)}
          >
            {publisher}
          </Button>
        ))}
      </div>
    </fieldset>
  );
}
