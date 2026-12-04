// The intent of a generic action (`@/generic`): the inputs that the page fills, and the typed ones
// in the form that the interface takes. The registry picks the implementation.

import { multisigOf, type Slots, type WalletState } from "@/data";
import { fail } from "@/devnet/errors";
import { mintDecimals } from "@/devnet/holdings";
import type { IntentRequest } from "@/devnet/intent";
import { nextIndex } from "@/devnet/multisig-requests";
import { newKey } from "@/devnet/new-key";
import { units } from "@/devnet/quotes";
import type { NewKey } from "@/devnet/send";
import type { GenericAction, GenericField } from "@/generic";

/// Integers up to 32 bits go as JSON numbers, and wider ones as strings that keep every digit.
const NUMBER_TYPES = new Set(["u8", "u16", "u32", "i8", "i16", "i32"]);

export interface GenericIntent {
  intent: IntentRequest;
  newKeys: NewKey[];
}

function list(value: string): string[] {
  return value
    .split(/[\s,]+/)
    .map((item) => item.trim())
    .filter((item) => item !== "");
}

async function typed(field: GenericField, value: string, slots: Slots): Promise<unknown> {
  if (value === "") return null;

  switch (field.kind) {
    case "address":
    case "text":
      return value;
    case "addresses":
      return list(value);
    case "texts":
      return value.split(",").map((item) => item.trim());
    case "flag":
      return value === "yes";
    case "integer":
      return NUMBER_TYPES.has(field.type) ? Number(value) : value;
    case "amount": {
      const mint = field.mintInput === null ? "" : (slots.values[field.mintInput] ?? "");
      return units(value, await mintDecimals(mint)).toString();
    }
  }
}

export async function genericIntent(
  action: GenericAction,
  slots: Slots,
  wallet: WalletState
): Promise<GenericIntent> {
  const multisig = multisigOf(wallet, slots);
  const newKeys: NewKey[] = [];
  const filled = await Promise.all(
    action.auto.map(async (input): Promise<[string, unknown]> => {
      switch (input.fill) {
        case "vault":
          return [input.name, wallet.vault];
        case "newKey": {
          const key = await newKey();
          newKeys.push(key);
          return [input.name, key.address];
        }
        case "multisig":
          return [
            input.name,
            multisig?.address ?? fail({ kind: "wallet", reason: "Pick a multisig." }),
          ];
        case "nextIndex":
          return [input.name, await nextIndex(multisig?.address ?? "")];
      }
    })
  );
  const entered = await Promise.all(
    action.fields.map(
      async (field): Promise<[string, unknown]> => [
        field.name,
        await typed(field, (slots.values[field.name] ?? "").trim(), slots),
      ]
    )
  );

  return {
    intent: { interface: action.interface, inputs: Object.fromEntries([...filled, ...entered]) },
    newKeys,
  };
}
