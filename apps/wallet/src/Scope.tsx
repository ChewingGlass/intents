// The scope page: what this bunker can do, and who can change it. A person states a goal in the
// story box, or uses the section that names the goal. Every change is one message that the owner
// reviews and signs. The bunker controls its own list until it hands control to another key.

import { Button } from "@solana/ui/button";
import { useMemo, useRef, useState } from "react";

import type { Landed, WalletState } from "@/data";
import { takeAllowRequest } from "@/devnet/allow-request";
import { useCatalog } from "@/devnet/catalog";
import { describeUnknown } from "@/devnet/errors";
import { useGoverningScope } from "@/devnet/governing-scope";
import { useOwnGuard } from "@/devnet/guard-lockout";
import type { ScopeView } from "@/devnet/scope";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { useSlotTime } from "@/devnet/version-age";
import { STORY_IDS, type StoryId } from "@/model/story-definitions";
import { storyContext } from "@/model/story-parse";
import { storyValues } from "@/model/story-values";
import { Warning } from "@/ScopeSettings";
import { AllowedSection } from "@/scope/AllowedSection";
import { ChangeConfirm, type ProposedChange } from "@/scope/ChangeConfirm";
import { PaySections } from "@/scope/PaySections";
import { allowPublisher, PublishersSection } from "@/scope/PublishersSection";
import { RestrictionsSection } from "@/scope/RestrictionsSection";
import { ScopeBanners } from "@/scope/ScopeBanners";
import { ScopedBunker } from "@/scope/ScopedBunker";
import { ControlSection, TimingSection } from "@/scope/SettingsSections";
import { StoryBox } from "@/scope/StoryBox";
import { StoryIdeas } from "@/scope/StoryIdeas";
import { ScopePageContext, type ScopePageState, useHeldEntries } from "@/scope/scope-page-context";
import { Page } from "./Shell";

const TITLE = "Scope";
const SUBTITLE = "What this bunker can do, and who can change it.";

/// The stories that change the bunker's own list of actions, which a followed list overrides.
const LIST_STORIES: ReadonlySet<StoryId> = new Set([
  "allowPublisher",
  "onlyPublisher",
  "allowAction",
  "allowProvider",
  "onlySends",
  "sendToContactsOnly",
  "limitSend",
  "limitOutflow",
  "removeOutflowLimit",
  "blockUnlistedTokens",
]);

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
        <Page title={TITLE} description="Reading this bunker's list…">
          {null}
        </Page>
      );
    case "failed":
      return (
        <Page title={TITLE} description={SUBTITLE}>
          <Warning>This bunker's list did not load: {describeUnknown(scope.error)}</Warning>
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

/// The change that the command bar asked this page to confirm, read once.
function useRequestedChange(): [ProposedChange | null, () => void] {
  const [requested, setRequested] = useState<ProposedChange | null>(() => {
    const rule = takeAllowRequest();

    return rule?.startsWith("org:") === true ? allowPublisher(rule.slice("org:".length)) : null;
  });

  return [requested, () => setRequested(null)];
}

function ScopeContent(props: PageProps & { own: ScopeView; governing: ScopeView }) {
  const { own, governing, wallet } = props;
  const catalog = useCatalog().data;
  const held = useHeldEntries(governing);
  const slotTime = useSlotTime();
  const guard = useOwnGuard(own.address, wallet.vault).data;
  const [storyText, setStoryText] = useState("");
  const storyInput = useRef<HTMLInputElement | null>(null);
  const [requested, closeRequested] = useRequestedChange();
  const following = own !== governing;
  const context = useMemo(
    () =>
      storyContext(
        wallet,
        catalog === undefined ? new Map() : storyValues(catalog),
        wallet.offered?.lists ?? new Map(),
        STORY_IDS.filter((story) => !following || !LIST_STORIES.has(story))
      ),
    [wallet, catalog, following]
  );
  const state: ScopePageState = {
    own,
    governing,
    catalog,
    held,
    readOnly:
      own.authority === wallet.vault
        ? null
        : "Another key controls this list, so this bunker cannot change it.",
    wallet,
    onLanded: props.onLanded,
    startStory: (text) => {
      setStoryText(text);
      storyInput.current?.focus();
    },
    world:
      catalog === undefined || held === undefined
        ? undefined
        : {
            scope: own,
            held,
            catalog,
            contacts: wallet.book.length,
            slotTime,
            tokens: wallet.holdings,
            guard,
          },
  };

  return (
    <ScopePageContext.Provider value={state}>
      <Page title={TITLE} description={SUBTITLE}>
        {requested !== null && (
          <ChangeConfirm
            change={requested}
            scope={own}
            onLanded={props.onLanded}
            onClose={closeRequested}
          />
        )}
        <ScopeBanners />
        <PublishersSection />
        <StoryBox context={context} text={storyText} onText={setStoryText} inputRef={storyInput} />
        {state.readOnly === null && <StoryIdeas context={context} onStart={state.startStory} />}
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
