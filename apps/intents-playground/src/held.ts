// What a request still needs before the page sends it. The page holds a request with a missing
// or malformed value, and says what to supply, so that no answer of the service stands in for a
// form check.

import { isAddress } from "@intents/client/encoding";
import type { Candidate, InterfaceDocument } from "@intents/client/service";
import type { FormValues } from "@/intent";

/// The input types whose value is a base58 address.
const ADDRESS_TYPES = new Set(["address", "mint"]);

export type HoldKind = "loading" | "implementation" | "input" | "feePayer" | "localOnly";

export interface Hold {
  kind: HoldKind;
  text: string;
}

export interface PlanForm {
  document: InterfaceDocument | null;
  values: FormValues;
  /// The inputs that an earlier intent of the plan fills.
  chained: ReadonlySet<string>;
  selected: Pick<Candidate, "recipe"> | null;
  feePayer: string;
  /// The page runs beside a local surfnet, with the local wallet that builds private spends.
  localStack: boolean;
}

/// Why the plan request cannot go yet, in the order that the form asks for the values. Empty when
/// it can go.
export function planHolds(form: PlanForm): Hold[] {
  const { document } = form;

  if (document === null) return [{ kind: "loading", text: "The interface is still loading." }];

  return [
    ...inputHolds(document, form.values, form.chained),
    ...implementationHolds(form.selected, form.localStack),
    ...(document.read ? [] : feePayerHolds(form.feePayer)),
  ];
}

function inputHolds(
  document: InterfaceDocument,
  values: FormValues,
  chained: ReadonlySet<string>
): Hold[] {
  return document.inputs.flatMap((input): Hold[] => {
    if (chained.has(input.name)) return [];

    const value = (values[input.name] ?? "").trim();

    if (value === "") {
      return input.optional ? [] : [{ kind: "input", text: `Fill in ${input.name}.` }];
    }

    return ADDRESS_TYPES.has(input.type) && !isAddress(value)
      ? [{ kind: "input", text: `${input.name} is not a base58 address.` }]
      : [];
  });
}

function implementationHolds(
  selected: Pick<Candidate, "recipe"> | null,
  localStack: boolean
): Hold[] {
  if (selected === null) {
    return [{ kind: "implementation", text: "Choose an implementation that applies." }];
  }

  return selected.recipe === "shielded" && !localStack
    ? [
        {
          kind: "localOnly",
          text: "A private spend needs the local wallet, which runs only beside a local surfnet.",
        },
      ]
    : [];
}

/// The fee payer that a request names, or the reason that it names none.
export function feePayerHolds(feePayer: string): Hold[] {
  const payer = feePayer.trim();

  if (payer === "") return [{ kind: "feePayer", text: "Choose who pays the fee." }];

  return isAddress(payer)
    ? []
    : [{ kind: "feePayer", text: "The fee payer is not a base58 address." }];
}

/// The payers of a matches request. The service checks the implementations without a fee payer,
/// so a missing or malformed one is left out rather than sent.
export function matchPayers(feePayer: string): { payers?: { fee: string } } {
  return feePayerHolds(feePayer).length === 0 ? { payers: { fee: feePayer.trim() } } : {};
}
