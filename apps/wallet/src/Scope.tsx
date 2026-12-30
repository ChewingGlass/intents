// The scope page: what this bunker can do, and who can change it. A person types a scope action in
// the page's command bar, or uses the section that names the goal, which writes the action in the
// bar. The bar offers the published actions that change the bunker's own scope, and every change
// is one message that the owner reviews in the preview and signs. The bunker controls its own
// scope until it hands control to another key.

import type { InterfaceDefinition } from "@intents/client/service";
import type { CommandContext } from "@intents/command/context";
import { NO_LOOKUPS } from "@intents/command/lookups";
import { ownScopeFills } from "@intents/command/model/grammar";
import { NOTHING_OFFERED } from "@intents/command/model/offered";
import type { Placement } from "@intents/command/parse";
import { NO_PROBES } from "@intents/command/probes";
import { NO_QUOTES } from "@intents/command/quotes";
import { Button } from "@solana/ui/button";
import { useEffect, useState } from "react";

import type { Landed, WalletState } from "@/data";
import { takeAllowRequest } from "@/devnet/allow-request";
import { useCatalog } from "@/devnet/catalog";
import { describeUnknown } from "@/devnet/errors";
import { useGoverningScope } from "@/devnet/governing-scope";
import type { ScopeView } from "@/devnet/scope";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { SCOPE_THEMES, themeOf } from "@/model/registry-values";
import { Warning } from "@/ScopeSettings";
import { AllowedSection } from "@/scope/AllowedSection";
import { allowPublisher, placementOf } from "@/scope/commands";
import { PaySections } from "@/scope/PaySections";
import { PublishersSection } from "@/scope/PublishersSection";
import { RestrictionsSection } from "@/scope/RestrictionsSection";
import { ScopeBanners } from "@/scope/ScopeBanners";
import { ScopedBunker } from "@/scope/ScopedBunker";
import { NotPossibleYet, ScopeIdeas } from "@/scope/ScopeIdeas";
import { ControlSection, MessagesSection, TimingSection } from "@/scope/SettingsSections";
import { ScopePageContext, type ScopePageState, useHeldEntries } from "@/scope/scope-page-context";
import { IntentPanel, type Surface, surfaced } from "./Intent";
import { Page } from "./Shell";

const TITLE = "Scope";
const SUBTITLE = "What this bunker can do, and who can change it.";

const QUESTION = "What do you want this bunker to do or not do?";

/// Whether `definition` changes the bunker's own scope: a scope or guard action that takes it.
export const changesOwnScope = (definition: InterfaceDefinition): boolean =>
  SCOPE_THEMES.includes(themeOf(definition.id)) &&
  definition.inputs.some((input) => ownScopeFills(input, "wallet"));

const SCOPE_SURFACE: Surface = {
  label: QUESTION,
  placeholder: "Such as: only allow sends",
  offers: changesOwnScope,
  ideas: (actions, place, context) => (
    <ScopeIdeas actions={actions} onPlace={place} context={context} />
  ),
  unmatched: (text) => <NotPossibleYet text={text} />,
};

interface PageProps {
  wallet: WalletState;
  onLanded: (landed: Landed) => void;
  onOpened: (session: Session) => void;
}

export function ScopePage(props: PageProps) {
  const session = useSession();
  const scope = useGoverningScope(session);

  switch (scope.kind) {
    case "loading":
      return (
        <Page title={TITLE} description="Reading this bunker's scope…">
          {null}
        </Page>
      );
    case "failed":
      return (
        <Page title={TITLE} description={SUBTITLE}>
          <Warning>This bunker's scope did not load: {describeUnknown(scope.error)}</Warning>
          <Button className="self-start" variant="secondary" onClick={scope.retry}>
            Try again
          </Button>
        </Page>
      );
    case "own":
      return <ScopeContent {...props} own={scope.own} governing={scope.own} />;
    case "followed":
      return <ScopeContent {...props} own={scope.own} governing={scope.followed} />;
    default:
      return scope satisfies never;
  }
}

/// The context in which the page writes a section's command, as its bar reads it.
function barContext(wallet: WalletState): CommandContext<WalletState> {
  return {
    wallet,
    offered: surfaced(wallet.offered ?? NOTHING_OFFERED, SCOPE_SURFACE),
    scope: { kind: "wallet" },
    matches: new Map(),
    fits: new Map(),
    quotes: NO_QUOTES,
    lookups: NO_LOOKUPS,
    probes: NO_PROBES,
    recent: [],
  };
}

/// The command that the page writes in its bar: a section's action, or the publisher that the main
/// command bar asked this page to allow, once the offer loads. Each start is a new placement, so the
/// bar takes it even when the text is the same.
function useStartedCommand(wallet: WalletState): [Placement | null, ScopePageState["start"]] {
  const [started, setStarted] = useState<Placement | null>(null);
  const [requested] = useState(takeAllowRequest);
  const context = barContext(wallet);
  const start: ScopePageState["start"] = (request) => {
    const placement = placementOf(request, context);
    if (placement !== null) setStarted(placement);
  };
  const loaded = wallet.offered !== null && wallet.offered !== undefined;

  // biome-ignore lint/correctness/useExhaustiveDependencies: runs once, when the offer loads.
  useEffect(() => {
    if (loaded && requested?.startsWith("org:") === true)
      start(allowPublisher(requested.slice("org:".length)));
  }, [loaded]);

  return [started, start];
}

function ScopeContent(props: PageProps & { own: ScopeView; governing: ScopeView }) {
  const { own, governing, wallet } = props;
  const catalogRead = useCatalog();
  const catalog = catalogRead.data;
  const held = useHeldEntries(governing);
  const [started, start] = useStartedCommand(wallet);
  const state: ScopePageState = {
    own,
    governing,
    catalog,
    held,
    readOnly:
      own.authority === wallet.vault
        ? null
        : "Another key controls this scope, so this bunker cannot change it.",
    wallet,
    onLanded: props.onLanded,
    start,
  };

  return (
    <ScopePageContext.Provider value={state}>
      <Page title={TITLE} description={SUBTITLE}>
        <ScopeBanners />
        {catalogRead.isError && (
          <p className="type-body-sm text-danger">
            The wallet could not read the registry's actions, so this page cannot say what this
            bunker can do. Reload the page to try again.
          </p>
        )}
        <PublishersSection />
        {state.readOnly === null ? (
          <IntentPanel
            scope={{ kind: "wallet" }}
            wallet={wallet}
            onLanded={props.onLanded}
            started={started}
            surface={SCOPE_SURFACE}
          />
        ) : (
          <p className="type-body-sm text-subtle">{state.readOnly}</p>
        )}
        <AllowedSection />
        <RestrictionsSection />
        <PaySections />
        <TimingSection />
        <MessagesSection />
        <ControlSection />
        <ScopedBunker onOpened={props.onOpened} />
      </Page>
    </ScopePageContext.Provider>
  );
}
