import { NO_LOOKUPS } from "@intents/command/lookups";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { OFFERED } from "@intents/command/test/definitions";
import { VAULT } from "@intents/command/test/wallet";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { AppSidebar, hashOf, routeOf } from "@/Shell";
import { testWallet } from "@/test/wallet";

vi.mock("@/devnet/scope", () => ({ SCOPE_MODE_LABEL: {} }));

// biome-ignore lint/security/noSecrets: a public devnet address.
const OPS = "7xKXtg2CW87d97TXJSDpbD5jBkheTqA83TZRuJosgAsU";

const ops = {
  name: "Ops",
  address: OPS,
  vault: VAULT,
  members: [VAULT],
  voters: [VAULT],
  executors: [VAULT],
  threshold: 1,
  timeLockSeconds: 0,
  holdings: [],
  proposals: [],
  firstListedIndex: "1",
};

function sidebar(): string {
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  const wallet = testWallet({
    offered: OFFERED,
    book: [{ name: "Ops", address: OPS, kind: "multisig" }],
    multisigs: [ops],
  });
  const context = {
    wallet,
    offered: OFFERED,
    scope: { kind: "wallet" as const },
    matches: new Map(),
    fits: new Map(),
    quotes: NO_QUOTES,
    lookups: NO_LOOKUPS,
    probes: NO_PROBES,
    recent: [],
  };

  return renderToStaticMarkup(
    <AppSidebar
      route={{ page: "multisig", address: OPS }}
      wallet={wallet}
      commands={{ context, onStart: () => undefined }}
      current={{ label: "Wallet", wallets: 1 }}
      onCancelTexts={() => undefined}
      onDisconnect={() => undefined}
    />
  );
}

describe("the sidebar", () => {
  it("shows a followed multisig by its book label, and links its page by address", () => {
    const markup = sidebar();
    expect(markup).toContain(">Ops<");
    expect(markup).toContain(`href="#ms-${OPS}"`);
    expect(markup).toContain("Actions");
  });

  it("routes a multisig's page by its address", () => {
    expect(routeOf(hashOf({ page: "multisig", address: OPS }))).toEqual({
      page: "multisig",
      address: OPS,
    });
  });

  it("has no item for the removed organizations page", () => {
    expect(sidebar()).not.toContain("Organizations");
  });

  it("opens the scope page for the hash of the action sources and of the removed page", () => {
    expect(routeOf("#action-sources")).toEqual({ page: "scope" });
    expect(routeOf("#organizations")).toEqual({ page: "scope" });
  });

  it("routes a batch's page by its multisig and its index", () => {
    const route = { page: "batch" as const, address: OPS, index: "7" };

    expect(hashOf(route)).toBe(`#ms-${OPS}/batch/7`);
    expect(routeOf(hashOf(route))).toEqual(route);
  });
});
