// The chewing.glass interface definitions from `intents/definitions`, as the registry serves them,
// and a wallet that the registry offers them to.

import type { InterfaceDefinition } from "@sdp/intents-client/service";
import { z } from "zod";
import { COVERED, CURATED, type WalletState, withoutVersion } from "@/data";
import { type GenericAction, genericAction } from "@/generic";
import { testWallet } from "@/test/wallet";

const FILES = import.meta.glob(
  "../../../../intents/definitions/chewing.glass/interfaces/**/*.json",
  {
    eager: true,
    import: "default",
  }
);

const ArrayType = z.object({ array: z.string() });
const Definition = z.object({
  id: z.string(),
  version: z.string(),
  read: z.literal(true).optional(),
  inputs: z.array(
    z.object({
      name: z.string(),
      type: z.union([z.string(), ArrayType]),
      signer: z.boolean().optional(),
      optional: z.boolean().optional(),
      labelKind: z.string().optional(),
      display: z
        .object({
          amount: z
            .union([z.object({ mint: z.string() }), z.object({ decimals: z.string() })])
            .optional(),
        })
        .optional(),
    })
  ),
  outputs: z.array(z.object({ name: z.string(), type: z.union([z.string(), ArrayType]) })),
  display: z.string(),
  postConditions: z.array(z.object({ message: z.string() })),
});

export const DEFINITIONS: ReadonlyMap<string, InterfaceDefinition> = new Map(
  Object.values(FILES).map((file) => {
    const definition = Definition.parse(file);
    return [definition.id, definition];
  })
);

export function definition(id: string): InterfaceDefinition {
  const found = DEFINITIONS.get(id);
  if (found === undefined) throw new Error(`no definition ${id}`);
  return found;
}

/// The generic actions for the interfaces that no curated action covers.
export const GENERIC: GenericAction[] = [...DEFINITIONS.values()]
  .filter((found) => !COVERED.has(found.id) && found.read !== true)
  .map(genericAction)
  .filter((action): action is GenericAction => action !== null);

/// A test wallet that the registry offers every curated action and `generic` to.
export function offeredWallet(
  overrides: Partial<WalletState> = {},
  generic = GENERIC
): WalletState {
  return testWallet({
    offered: {
      interfaces: new Set([
        ...CURATED,
        ...generic.map((action) => withoutVersion(action.interface)),
      ]),
      implementations: new Set([
        "chewing.glass/orca.whirlpools.swap",
        "chewing.glass/kamino.lend.vault.deposit",
        "chewing.glass/kamino.lend.vault.withdraw",
        "chewing.glass/pumpFun.curve.launch",
        "chewing.glass/metaplex.core.mint",
        "chewing.glass/token2022.create",
        "chewing.glass/splToken.create",
        "chewing.glass/marinade.liquid",
        "chewing.glass/splStakePool.liquid",
        "chewing.glass/stakeProgram.delegate",
        "chewing.glass/pumpFun.curve.swap.buy",
        "chewing.glass/pumpFun.curve.swap.sell",
      ]),
      definitions: DEFINITIONS,
      generic,
      organizations: ["chewing.glass"],
    },
    ...overrides,
  });
}
