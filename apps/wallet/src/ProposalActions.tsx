// The votes of one proposal row. A button shows only for an action that the registry offers, that
// the proposal's state allows, and that the service finds to fit: an implementation applies to the
// command and each of its reads answers. A button starts its command in the multisig's own bar.

import type { CommandContext } from "@intents/command/context";
import { commandFits } from "@intents/command/fill/fit";
import type { CommandService } from "@intents/command/fill/service";
import { SCOPE_LABEL_KIND } from "@intents/command/model/live";
import { type Placement, parse } from "@intents/command/parse";
import { type RowAction, valuesRowActions } from "@intents/command/row-actions";
import { wordsOf } from "@intents/command/words";
import { RiMore2Line } from "@remixicon/react";
import { Button } from "@solana/ui/button";
import { Menu } from "@solana/ui/menu";
import { useQueries } from "@tanstack/react-query";

import type { MultisigAccount, Proposal, WalletState } from "@/data";
import { commandService } from "@/devnet/command-service";
import { useSession } from "@/devnet/session-context";
import { FIT_FRESH_MS } from "@/Flow";
import { proposalVotes, type Vote, type VoteButton, voteButtons, voteOf } from "@/model/votes";
import { TOUCH_BUTTON } from "@/touch";

/// The label kind of a proposal's index, which the offered proposal list states.
const PROPOSAL_LABEL_KIND = "proposal";

interface ProposalCandidates {
  votes: Vote[];
  candidates: RowAction[];
}

/// The offered actions that the proposal's state allows, each with its command.
export function proposalActions(
  proposal: Proposal,
  multisig: MultisigAccount,
  context: CommandContext<WalletState>
): ProposalCandidates {
  const votes = proposalVotes(proposal, multisig, context.wallet.vault);
  const row = {
    values: { [SCOPE_LABEL_KIND]: multisig.address, [PROPOSAL_LABEL_KIND]: proposal.index },
  };
  const candidates = valuesRowActions(row, context).filter((offered) => {
    const vote = voteOf(offered);
    return vote !== undefined && votes.includes(vote);
  });

  return { votes, candidates };
}

export async function proposalActionFits(
  offered: RowAction,
  context: CommandContext,
  service: CommandService,
  feePayer: string
): Promise<boolean> {
  const parsed = parse(wordsOf(offered.placement.text), context);
  if (parsed.action?.id !== offered.action.id || parsed.action.version !== offered.action.version)
    return false;

  return commandFits(parsed, context, service, feePayer);
}

/// One fit for each proposal and action, kept as long as a command's fit.
function useFitting(
  proposal: Proposal,
  multisig: MultisigAccount,
  context: CommandContext<WalletState>,
  candidates: RowAction[]
): RowAction[] {
  const feePayer = useSession().owner.address;
  const fits = useQueries({
    queries: candidates.map((offered) => ({
      queryKey: [
        "proposal-fit",
        context.wallet.vault,
        feePayer,
        multisig.address,
        proposal.transaction,
        proposal.index,
        offered.action.id,
        offered.action.version,
        offered.placement.text,
      ],
      queryFn: () => proposalActionFits(offered, context, commandService, feePayer),
      staleTime: FIT_FRESH_MS,
      retry: false,
    })),
  });

  return candidates.filter((_, at) => fits[at]?.data === true);
}

/// The buttons of the proposal's row, once the service answers whether each action fits.
export function useProposalButtons(
  proposal: Proposal,
  multisig: MultisigAccount,
  context: CommandContext<WalletState>
): VoteButton[] {
  const { votes, candidates } = proposalActions(proposal, multisig, context);
  const fitting = useFitting(proposal, multisig, context, candidates);

  return voteButtons(fitting, votes);
}

type Start = (placement: Placement) => void;

/// The buttons of a wide screen, under the row's text, so the status beside it never moves.
export function VoteButtonRow(props: { buttons: VoteButton[]; onStart: Start }) {
  if (props.buttons.length === 0) return null;

  return (
    <div className="flex flex-wrap gap-2xs pt-2xs max-md:hidden">
      {props.buttons.map((button) => (
        <Button
          key={button.offered.action.id}
          size="xs"
          variant={button.vote === "approve" ? "primary" : "secondary"}
          onClick={() => props.onStart(button.offered.placement)}
        >
          {button.label}
        </Button>
      ))}
    </div>
  );
}

/// The same actions in the row's ⋯ menu on a narrow screen.
export function VoteMenu(props: { buttons: VoteButton[]; onStart: Start }) {
  if (props.buttons.length === 0) return null;

  return (
    <Menu.Root>
      <Menu.Trigger
        render={
          <Button
            size="xs"
            variant="ghost"
            aria-label="Actions"
            className={`md:hidden ${TOUCH_BUTTON}`}
            icon={<RiMore2Line />}
          />
        }
      />
      <Menu.Portal>
        <Menu.Positioner align="end">
          <Menu.Popup>
            {props.buttons.map((button) => (
              <Menu.Item
                key={button.offered.action.id}
                onClick={() => props.onStart(button.offered.placement)}
              >
                {button.label}
              </Menu.Item>
            ))}
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}
