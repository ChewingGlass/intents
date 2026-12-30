import type { InterfaceDefinition } from "@intents/client/service";
import { describe, expect, it } from "vitest";

import { historyDisplay, intentKey } from "@/Activity";
import { testWallet } from "@/test/wallet";

describe("intentKey", () => {
  it("gives two intents of one transaction that fail to decode alike their own keys", () => {
    const failed = { decodeError: "the builder result does not parse" };
    const keys = [failed, failed].map((intent, index) => intentKey(intent, index));

    expect(new Set(keys).size).toBe(2);
  });
});

describe("historyDisplay", () => {
  // biome-ignore lint/security/noSecrets: a public devnet address.
  const OWN = "Sj5Yv1aPgjEAwvMYEq8JkY1pgNKxeyGBvzWkFHXSvYZh";
  const ALLOW = "solana.org/scope.story.allowPublisher";
  const allow: InterfaceDefinition = {
    id: ALLOW,
    version: "1.1.0",
    inputs: [
      { name: "scope", type: "address" },
      { name: "organization", type: "string", labelKind: "registry.organization" },
    ],
    outputs: [],
    display: "Allow everything from {inputs.organization} in scope {inputs.scope}",
    postConditions: [],
  };
  const offered = {
    definitions: new Map([[ALLOW, allow]]),
    implementations: new Map(),
    lists: new Map(),
    organizations: [],
  };
  const intent = (scope: string) => ({
    interface: `${ALLOW}@1.1.0`,
    inputs: { scope, organization: "chewing.glass" },
    display: `Allow everything from chewing.glass in scope ${scope.slice(0, 4)}…${scope.slice(-4)}`,
  });

  it("leaves out the bunker's own scope, as the landed card does", () => {
    const wallet = testWallet({ offered, ownScope: OWN });

    expect(historyDisplay(intent(OWN), wallet)).toBe("Allow everything from chewing.glass");
  });

  it("keeps a scope that is not the bunker's own", () => {
    // biome-ignore lint/security/noSecrets: a public devnet address.
    const other = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
    const wallet = testWallet({ offered, ownScope: OWN });

    expect(historyDisplay(intent(other), wallet)).toBe(
      "Allow everything from chewing.glass in scope 9WzD…AWWM"
    );
  });

  it("writes the service's display when the row has no inputs", () => {
    const wallet = testWallet({ offered, ownScope: OWN });
    const { interface: interfaceId, display } = intent(OWN);

    expect(historyDisplay({ interface: interfaceId, display }, wallet)).toBe(display);
  });
});
