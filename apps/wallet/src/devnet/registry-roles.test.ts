import type { Registry } from "@intents/client/service";
import { actionsIn } from "@intents/command/model/actions";
import { OFFERED } from "@intents/command/test/definitions";
import { describe, expect, it } from "vitest";

import { REGISTRY_AUTHORITIES, signableOffer } from "./registry-roles";

const VAULT = "vault";
const registry = (admin: string, gated: boolean): Registry => ({
  config: {
    admin,
    organizationsGated: gated,
    definitionPauseAuthority: admin,
    definitionPauseAdmin: "pause-admin",
  },
  scopeDefaults: { rules: ["org:solana.org"], maximumAge: 300 },
  organizations: [{ name: "solana.org", address: "org", authority: "someone" }],
  interfaces: [],
  implementations: [],
  circuits: [],
});

describe("registry roles", () => {
  it("maps every registry admin interface of the definitions to its authority", () => {
    const admin = actionsIn(OFFERED, "wallet")
      .map((action) => action.id)
      .filter((id) => id.startsWith("solana.org/registry."));
    expect(admin.filter((id) => REGISTRY_AUTHORITIES[id] === undefined)).toEqual([]);
  });

  it("hides the admin actions that the vault cannot sign, and keeps the rest", () => {
    const offer = signableOffer(OFFERED, registry("someone", true), VAULT);
    expect(offer.definitions.has("solana.org/registry.setAdmin")).toBe(false);
    expect(offer.definitions.has("solana.org/registry.createOrganization")).toBe(false);
    expect(offer.definitions.has("solana.org/token.transfer")).toBe(true);
  });

  it("hides the open of a bunker, which only the page runs", () => {
    const offer = signableOffer(OFFERED, registry(VAULT, false), VAULT);

    expect(OFFERED.definitions.has("solana.org/bunker.open")).toBe(true);
    expect(offer.definitions.has("solana.org/bunker.open")).toBe(false);
  });

  it("keeps an action that the vault holds the authority of", () => {
    const offer = signableOffer(OFFERED, registry(VAULT, false), VAULT);
    expect(offer.definitions.has("solana.org/registry.setAdmin")).toBe(true);
    expect(offer.definitions.has("solana.org/registry.createOrganization")).toBe(true);
    expect(offer.definitions.has("solana.org/registry.publish")).toBe(false);
    expect(offer.definitions.has("solana.org/registry.setDefinitionPaused")).toBe(true);
    expect(offer.definitions.has("solana.org/registry.setDefinitionPauseAuthority")).toBe(false);

    const pauseAdminOffer = signableOffer(OFFERED, registry(VAULT, false), "pause-admin");
    expect(pauseAdminOffer.definitions.has("solana.org/registry.setDefinitionPaused")).toBe(true);
    expect(pauseAdminOffer.definitions.has("solana.org/registry.setDefinitionPauseAuthority")).toBe(
      true
    );
  });
});
