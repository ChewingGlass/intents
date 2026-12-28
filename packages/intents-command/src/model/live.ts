// The values that the wallet offers live, by label kind. It names no action and no input: any input of
// these kinds takes these entries as suggestions. Each kind has one origin:
//
// - `stake.account`, `proposal` and `batch`: the rows of the offered list read whose array output states the
//   kind. The caller runs the read, as the wallet's `listRead` does.
// - `validator`: the cluster's vote accounts. No read lists them, because a recipe reads accounts
//   and the cluster's validator set is no account.
// - `multisig`: the multisigs that the person's own book labels with this kind.
// - `scope`: the scope of the current wallet. No other scope is known.
// - The label kind of a held position, such as `liquidity.position`: the held tokens that a
//   position read applies to (`positions.ts`).

import { short } from "#/model/addresses";
import { numberBalanceText, SOL_DECIMALS } from "#/model/holdings";
import { type CommandWallet, type Multisig, placeName, type StakeStatus } from "#/model/wallet";
import { BATCH_KIND, PROPOSAL_KIND, type ProposalVerb, takesVerb } from "./proposals";
import { OWN_SCOPE_KIND } from "./slot-type";

/// `value` is what the slot takes: an address, or a number for a proposal. `holder` is the address
/// that acts for the entry, such as a multisig's vault.
export interface LiveEntry {
  key: string;
  names: string[];
  label: string;
  detail: string;
  value: string;
  holder?: string;
  /// Set when the key's case matters, as a short address's does.
  exact?: true;
}

/// What the live sources read: the wallet, and the multisig that the command acts in, if any.
export interface LiveContext {
  wallet: CommandWallet;
  multisig: Multisig | undefined;
  /// The verb whose slot takes the entry. Without one, a proposal source offers every proposal.
  verb?: ProposalVerb;
  /// The statuses of the stake accounts that the slot takes. Without them, it takes any.
  stakeStatuses?: readonly StakeStatus[] | undefined;
}

type LiveSource = (context: LiveContext) => LiveEntry[];

export const STAKE_KIND = "stake.account";

/// The label kind that a multisig's page fills from its scope.
export const SCOPE_LABEL_KIND = "multisig";

/// "Validator <vote>" as "Validator vgcD…nWjG". Devnet names no validator, so a row writes the short
/// form, which the command reads back, instead of a vote address of 44 characters.
function validatorName(vote: string): string {
  return `Validator ${short(vote)}`;
}

/// The open proposals that the verb can act on now.
function openProposals({ multisig, verb }: LiveContext): LiveEntry[] {
  return (multisig?.proposals ?? [])
    .filter((proposal) => verb === undefined || takesVerb(proposal, verb))
    .map((proposal) => ({
      key: `#${proposal.index}`,
      names: [proposal.index],
      label: `#${proposal.index} ${proposal.offer?.description ?? proposal.description}`,
      detail: `${proposal.approvals.length} of ${multisig?.threshold ?? 1} approvals`,
      value: proposal.index,
    }));
}

const LIVE_SOURCES: Partial<Record<string, LiveSource>> = {
  validator: ({ wallet }) =>
    wallet.validators.map((validator) => ({
      key: short(validator.vote),
      names: [validator.vote],
      exact: true,
      label: validatorName(validator.vote),
      detail: `${validator.commission}% commission`,
      value: validator.vote,
    })),
  [STAKE_KIND]: ({ wallet, stakeStatuses }) =>
    wallet.stakes
      .filter((stake) => stakeStatuses?.includes(stake.status) ?? true)
      .map((stake) => ({
        key: stake.account,
        names: [],
        label: `${numberBalanceText(stake.amount, SOL_DECIMALS)} SOL with ${placeName(stake.vote, wallet)}`,
        detail: stake.status === "inactive" ? "ready to withdraw" : stake.status,
        value: stake.account,
      })),
  [SCOPE_LABEL_KIND]: ({ wallet }) =>
    wallet.multisigs.map((multisig) => ({
      key: multisig.name,
      names: [multisig.address],
      label: multisig.name,
      detail: short(multisig.address),
      value: multisig.address,
      holder: multisig.vault,
    })),
  [OWN_SCOPE_KIND]: ({ wallet }) =>
    wallet.ownScope === undefined
      ? []
      : [
          {
            key: short(wallet.ownScope),
            names: [wallet.ownScope],
            exact: true,
            label: "This bunker's scope",
            detail: short(wallet.ownScope),
            value: wallet.ownScope,
          },
        ],
  [PROPOSAL_KIND]: openProposals,
  [BATCH_KIND]: openProposals,
};

function heldPositions(labelKind: string, { wallet }: LiveContext): LiveEntry[] {
  return wallet.positions
    .filter((position) => position.labelKind === labelKind)
    .map((position) => ({
      key: position.mint,
      names: [],
      label: position.label,
      detail: position.detail,
      value: position.mint,
    }));
}

export function liveEntries(labelKind: string | null, context: LiveContext): LiveEntry[] {
  if (labelKind === null) return [];

  const source = LIVE_SOURCES[labelKind];
  return [...(source === undefined ? [] : source(context)), ...heldPositions(labelKind, context)];
}
