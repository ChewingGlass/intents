import { NO_LOOKUPS } from "@intents/command/lookups";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { OFFERED } from "@intents/command/test/definitions";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { ActionSources } from "@/ActionSources";
import { ACTION_SOURCES_HASH, ACTION_SOURCES_ID } from "@/action-sources";
import { NoActionMatch } from "@/Intent";
import { testWallet } from "@/test/wallet";

const contextWith = (chosen: string[]) => ({
  wallet: testWallet(),
  offered: { ...OFFERED, chosen },
  scope: { kind: "wallet" as const },
  matches: new Map(),
  fits: new Map(),
  quotes: NO_QUOTES,
  lookups: NO_LOOKUPS,
  probes: NO_PROBES,
  recent: [],
});

const callout = (text: string, chosen: string[]) =>
  renderToStaticMarkup(<NoActionMatch text={text} context={contextWith(chosen)} />);

describe("the callout for a command that matches no action", () => {
  it("names the sources that are off and links the section", () => {
    const markup = callout("zzzz", []);

    expect(markup).toContain("No action matches");
    expect(markup).toContain("chewing.glass");
    expect(markup).toContain(`href="${ACTION_SOURCES_HASH}"`);
  });

  it("stays away while the box is empty or every source is on", () => {
    expect(callout("", [])).toBe("");
    expect(callout("zzzz", ["solana.org", "chewing.glass"])).toBe("");
  });

  it("stays away while the typed words start an action", () => {
    expect(callout("sen", [])).toBe("");
  });
});

describe("the action sources", () => {
  it("is a section that a link can reach, in the words of a source", () => {
    const markup = renderToStaticMarkup(
      <ActionSources listed={["chewing.glass"]} enabled={[]} onEnabled={() => undefined} />
    );

    expect(markup).toContain(`id="${ACTION_SOURCES_ID}"`);
    expect(markup).toContain("Action sources");
    expect(markup).toContain("sources that you trust");
    expect(markup).not.toContain("rganization");
  });
});
