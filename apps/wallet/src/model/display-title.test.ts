import type { InterfaceDefinition } from "@intents/client/service";
import type { Offered } from "@intents/command/model/offered";
import { describe, expect, it } from "vitest";

import { typedTitle } from "./display-title";

const OWN = "GZ2oaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaanKrc";
const TRANSFER = "solana.org/token.transfer@^1";
const PAY_ALL = "solana.org/token.paymentAll@^1";
const WIDEN = "solana.org/scope.widen@^1";

const definition = (id: string, display: string, labelKind: string): InterfaceDefinition => ({
  id,
  version: "1.0.0",
  inputs: [
    { name: "scope", type: "address" },
    { name: "actions", type: { array: "string" }, labelKind },
  ],
  outputs: [],
  display,
  postConditions: [],
});

const LABELED = definition(
  "solana.org/scope.story.sendToLabeled",
  "Only allow {inputs.actions} to labeled addresses in scope {inputs.scope}",
  "registry.payout.recipient"
);
const ONLY = definition(
  "solana.org/scope.story.onlyActions",
  "Only allow {inputs.actions} in scope {inputs.scope}",
  "registry.interface"
);

const offered: Offered = {
  definitions: new Map([LABELED, ONLY].map((one) => [one.id, one])),
  implementations: new Map(),
  lists: new Map(),
  organizations: [],
  named: new Map([
    [
      "registry.payout.recipient",
      [
        { name: "sends", value: `${TRANSFER} to,${PAY_ALL} to`, detail: "" },
        { name: "token.transfer", label: "Send … to …", value: `${TRANSFER} to`, detail: "" },
        { name: "token.paymentAll", label: "Pay all", value: `${PAY_ALL} to`, detail: "" },
      ],
    ],
    [
      "registry.interface",
      [
        { name: "sends", value: `${TRANSFER},${PAY_ALL}`, detail: "" },
        { name: "scope changes", value: WIDEN, detail: "" },
        { name: "token.transfer", label: "Send … to …", value: TRANSFER, detail: "" },
      ],
    ],
  ]),
};

const intent = (interfaceId: string, actions: string[]) => ({
  interface: `${interfaceId}@2.0.0`,
  implementation: "",
  inputs: { scope: OWN, actions },
});

describe("the title of a scope change", () => {
  it("names a list by its group and leaves out the bunker's own scope", () => {
    const title = `Only allow ${TRANSFER} to, ${PAY_ALL} to to labeled addresses in scope GZ2o…nKrc`;

    expect(
      typedTitle(title, [intent(LABELED.id, [`${TRANSFER} to`, `${PAY_ALL} to`])], {
        ownScope: OWN,
        offered,
      })
    ).toBe("Only allow sends to labeled addresses");
  });

  it("names several groups, and an item outside them by its title", () => {
    const items = [TRANSFER, PAY_ALL, WIDEN];
    const title = `Only allow ${items.join(", ")} in scope GZ2o…nKrc`;

    expect(typedTitle(title, [intent(ONLY.id, items)], { ownScope: OWN, offered })).toBe(
      "Only allow sends and scope changes"
    );
    expect(
      typedTitle(`Only allow ${TRANSFER} in scope GZ2o…nKrc`, [intent(ONLY.id, [TRANSFER])], {
        ownScope: OWN,
        offered,
      })
    ).toBe("Only allow Send");
  });

  it("keeps another scope and a list that names something unlisted", () => {
    const other = {
      ...intent(ONLY.id, ["x.y/z@^1"]),
      inputs: { scope: "Other", actions: ["x.y/z@^1"] },
    };

    expect(
      typedTitle("Only allow x.y/z@^1 in scope Othe…ther", [other], { ownScope: OWN, offered })
    ).toBe("Only allow x.y/z@^1 in scope Othe…ther");
  });
});

const durationDefinition = (id: string, display: string, unit: string): InterfaceDefinition => ({
  id,
  version: "2.0.0",
  inputs: [
    { name: "scope", type: "address" },
    { name: "window", type: "u32", labelKind: `duration.${unit}` },
  ],
  outputs: [],
  display,
  postConditions: [],
});

const CAP = durationDefinition(
  "solana.org/guard.limitOutflow",
  "Let at most 0.5 SOL leave every {inputs.window} seconds under scope {inputs.scope}",
  "seconds"
);
const LOOSEN = durationDefinition(
  "solana.org/scope.setLoosenDelay",
  "Wait before allowing more for {inputs.window} hours in scope {inputs.scope}",
  "hours"
);
const withDurations: Offered = {
  ...offered,
  definitions: new Map([CAP, LOOSEN].map((one) => [one.id, one])),
};

const timed = (interfaceId: string, window: string) => ({
  interface: `${interfaceId}@2.0.0`,
  implementation: "",
  inputs: { scope: OWN, window },
});

describe("the title of a change with a duration", () => {
  it("states the duration in its largest whole unit, and leaves out the own scope", () => {
    const title = (window: string) =>
      `Let at most 0.5 SOL leave every ${window} seconds under scope GZ2o…nKrc`;
    const typed = (window: string) =>
      typedTitle(title(window), [timed(CAP.id, window)], { ownScope: OWN, offered: withDurations });

    expect(typed("86400")).toBe("Let at most 0.5 SOL leave every day");
    expect(typed("7200")).toBe("Let at most 0.5 SOL leave every 2 hours");
    expect(typed("90")).toBe("Let at most 0.5 SOL leave every 90 seconds");
  });

  it("converts a duration in another unit", () => {
    expect(
      typedTitle(
        "Wait before allowing more for 48 hours in scope GZ2o…nKrc",
        [timed(LOOSEN.id, "48")],
        { ownScope: OWN, offered: withDurations }
      )
    ).toBe("Wait before allowing more for 2 days");
  });
});
