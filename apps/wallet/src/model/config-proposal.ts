// A proposal to change a multisig lands even when Squads can never execute it. The execution checks
// the change against the members, so the preview checks it before the owner signs. An executed change
// also closes other proposals, which its text does not say.

import { withoutOrganization } from "@intents/command/model/actions";

import type { MultisigAccount } from "@/data";

type Inputs = Readonly<Record<string, unknown>>;

const PERMISSIONS = [
  { bit: 1, verb: "propose" },
  { bit: 2, verb: "vote" },
  { bit: 4, verb: "execute" },
];
const ALL_PERMISSIONS = 7;

function thresholdWarning(inputs: Inputs, { voters }: MultisigAccount): string | null {
  const threshold = Number(inputs.threshold);
  if (threshold === 0) return "This change cannot execute. A multisig needs at least 1 approval.";

  return threshold > voters.length
    ? `This change cannot execute. It needs ${threshold} approvals, and only ${voters.length} of the members can vote.`
    : null;
}

function addMemberWarning(inputs: Inputs, { members }: MultisigAccount): string | null {
  const permissions = Number(inputs.permissions);
  if (members.some((member) => member === inputs.newMember))
    return "This change cannot execute. The address is already a member.";

  if (permissions > ALL_PERMISSIONS)
    return `This change cannot execute. The permissions go up to ${ALL_PERMISSIONS}: 1 to propose, 2 to vote and 4 to execute, added together.`;

  if (permissions === 0)
    return "This change gives the new member no permission to propose, vote or execute.";

  const granted = PERMISSIONS.filter(({ bit }) => (permissions & bit) !== 0);
  return permissions === ALL_PERMISSIONS
    ? null
    : `The new member can only ${granted.map(({ verb }) => verb).join(" and ")}.`;
}

function removeMemberWarning(inputs: Inputs, multisig: MultisigAccount): string | null {
  const { members, voters, executors, threshold } = multisig;
  const stays = (member: string) => member !== inputs.oldMember;
  if (members.every(stays)) return "This change cannot execute. The address is not a member.";

  const votersLeft = voters.filter(stays).length;
  if (votersLeft < threshold)
    return `This change cannot execute. It leaves ${votersLeft} of the members with a vote, and a proposal needs ${threshold} approvals. Lower the threshold first.`;

  return executors.some(stays)
    ? null
    : "This change cannot execute. It leaves no member that can execute.";
}

/// Squads closes every proposal that a changed multisig has not approved yet.
function executeWarning(inputs: Inputs, { proposals }: MultisigAccount): string | null {
  const closed = proposals
    .filter(({ status }) => status === "active" || status === "draft")
    .filter(({ index }) => index !== String(inputs.transactionIndex))
    .map(({ index }) => `#${index}`);

  return closed.length === 0
    ? null
    : `This change also closes the open proposals that are not approved yet: ${closed.join(", ")}. Propose them again after it.`;
}

const WARNINGS: Readonly<
  Record<string, (inputs: Inputs, multisig: MultisigAccount) => string | null>
> = {
  "multisig.proposeThreshold": thresholdWarning,
  "multisig.proposeAddMember": addMemberWarning,
  "multisig.proposeRemoveMember": removeMemberWarning,
  "multisig.executeConfig": executeWarning,
};

/// Why a change of the multisig cannot do what it says, or what else it does. `null` when neither.
export function configProposalWarning(
  interfaceId: string,
  inputs: Inputs,
  multisig: MultisigAccount
): string | null {
  return WARNINGS[withoutOrganization(interfaceId)]?.(inputs, multisig) ?? null;
}
