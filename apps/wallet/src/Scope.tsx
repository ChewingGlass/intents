// The scope page: what this bunker can do, and who can change it. A person types a scope action in
// the page's command bar, or uses the section that names the goal, which writes the action in the
// bar. The bar offers the published actions that change the bunker's own scope, and every change
// is one message that the owner reviews in the preview and signs. The bunker controls its own
// scope until it hands control to another key.

import type { InterfaceDefinition } from "@intents/client/service";
import { ownScopeFills } from "@intents/command/model/grammar";
import type { Placement } from "@intents/command/parse";
import { Button } from "@solana/ui/button";
import { useState } from "react";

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
import { allowPublisherCommand } from "@/scope/commands";
import { PaySections } from "@/scope/PaySections";
import { PublishersSection } from "@/scope/PublishersSection";
import { RestrictionsSection } from "@/scope/RestrictionsSection";
import { ScopeBanners } from "@/scope/ScopeBanners";
import { ScopedBunker } from "@/scope/ScopedBunker";
import { NotPossibleYet, ScopeIdeas } from "@/scope/ScopeIdeas";
import { ControlSection, TimingSection } from "@/scope/SettingsSections";
import { ScopePageContext, type ScopePageState, useHeldEntries } from "@/scope/scope-page-context";
import { IntentPanel, type Surface } from "./Intent";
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
  ideas: (actions, start) => <ScopeIdeas actions={actions} onStart={start} />,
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

/// The command that the page writes in its bar: a section's action, or the publisher that the main
/// command bar asked this page to allow, read once. Each start is a new placement, so the bar takes
/// it even when the text is the same.
function useStartedCommand(): [Placement | null, (text: string) => void] {
  const [started, setStarted] = useState<Placement | null>(() => {
    const rule = takeAllowRequest();
    const text = rule?.startsWith("org:") === true ? allowPublisherCommand(rule.slice(4)) : null;

    return text === null ? null : { text, caret: text.length };
  });

  return [started, (text) => setStarted({ text, caret: text.length })];
}

function ScopeContent(props: PageProps & { own: ScopeView; governing: ScopeView }) {
  const { own, governing, wallet } = props;
  const catalog = useCatalog().data;
  const held = useHeldEntries(governing);
  const [started, start] = useStartedCommand();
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
        <ControlSection />
        <ScopedBunker onOpened={props.onOpened} />
      </Page>
    </ScopePageContext.Provider>
  );
}
