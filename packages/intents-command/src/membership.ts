// The slots of a multisig's change that take a member to remove or an address to add. The rows show
// only an address that the change can take. A typed name keeps its meaning, so the problem can say why.

import { short } from "#/model/addresses";
import type { SlotStep } from "#/model/grammar";
import type { Choice, SlotContext } from "./choices";

type Membership = "member" | "outsider";

const MEMBERSHIP_BY_INPUT: ReadonlyMap<string, Membership> = new Map([
  ["oldMember", "member"],
  ["newMember", "outsider"],
]);

/// Whether the multisig can take `address` in this slot. Any address passes when the slot asks for no
/// membership, or when the wallet did not read the members.
function fits(step: SlotStep, address: string, { acting }: SlotContext): boolean {
  const wanted = MEMBERSHIP_BY_INPUT.get(step.key);
  const { members, vault } = acting.multisig ?? {};
  if (wanted === undefined || members === undefined) return true;

  return wanted === "member"
    ? members.includes(address)
    : !members.includes(address) && address !== vault;
}

/// The choices that the change can take. A member to remove needs no name, so a member without one
/// shows its address.
export function fittingChoices(step: SlotStep, choices: Choice[], slot: SlotContext): Choice[] {
  const named = choices.filter(({ value }) => fits(step, value, slot));
  if (MEMBERSHIP_BY_INPUT.get(step.key) !== "member") return named;

  const unnamed = (slot.acting.multisig?.members ?? []).filter(
    (member) => !named.some(({ value }) => value === member)
  );
  return [...named, ...unnamed.map(addressChoice)];
}

const addressChoice = (address: string): Choice => ({
  key: address,
  names: [],
  label: short(address),
  detail: "a member without a name",
  value: address,
});

export function membershipProblem(
  step: SlotStep,
  typed: string,
  address: string,
  slot: SlotContext
): string | null {
  const { multisig } = slot.acting;
  if (multisig === undefined || fits(step, address, slot)) return null;
  if (address === multisig.vault) return `${typed} is the vault of ${multisig.name}`;

  return MEMBERSHIP_BY_INPUT.get(step.key) === "member"
    ? `${typed} is not a member of ${multisig.name}`
    : `${typed} is already a member of ${multisig.name}`;
}
