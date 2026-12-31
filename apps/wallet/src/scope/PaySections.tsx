// "Who it can pay" and "How much can leave": the governing scope's sends in one sentence each, and
// the controls that limit them. Each button writes the published story for every send in the page's
// bar, as one change.

import { Button } from "@solana/ui/button";

import { MAKE_LABELS_WAIT, useLabelDelay } from "@/devnet/label-delay";
import { InfoHint } from "@/InfoHint";
import { durationWords } from "@/model/duration";
import { reachSentence } from "@/model/reach-sentence";
import { RECIPIENT_KIND, recipientCount } from "@/model/recipients";
import { bookLimitKinds, payReach, sendLimits } from "@/model/send-limits";
import { ScopeGuards } from "@/ScopeSettings";
import { LABELED_ONLY, LIMIT_SENDS } from "./commands";
import { Section } from "./Section";
import { useScopePage } from "./scope-page-context";

/// A label that is added counts for "only to labeled addresses" at once, so that limit holds only
/// while a new label waits.
function LabelWait(props: { editable: boolean }) {
  const page = useScopePage();
  const delay = useLabelDelay(page.own.address, page.wallet.vault);
  if (delay === undefined) return null;
  if (delay > 0)
    return <p className="type-body-sm text-subtle">New labels wait {durationWords(delay)}.</p>;

  return (
    <div className="flex flex-col gap-2xs">
      <p className="flex items-center gap-xs type-body-sm text-subtle">
        A new label counts at once.
        <InfoHint label="About: New labels">
          A stolen key can add a label and pay it at once, unless new labels wait.
        </InfoHint>
      </p>
      {props.editable && (
        <Button
          size="sm"
          variant="secondary"
          className="self-start"
          onClick={() => page.start(MAKE_LABELS_WAIT)}
        >
          Make new labels wait
        </Button>
      )}
    </div>
  );
}

/// A scope written before a limit named a kind lets a send pay any label, the bunker's own scope
/// included. The labeled addresses story adds a restriction to wallet labels, which tightens at once.
function AnyKindOffer() {
  const page = useScopePage();

  return (
    <div className="flex flex-col gap-2xs">
      <p className="type-body-sm text-subtle">
        A send can go to any label, the bunker's own scope included.
      </p>
      <Button
        size="sm"
        variant="secondary"
        className="self-start"
        onClick={() => page.start(LABELED_ONLY)}
      >
        Only allow sends to wallet labels
      </Button>
    </div>
  );
}

export function PaySections() {
  const page = useScopePage();
  if (page.catalog === undefined || page.held === undefined) return null;

  const rows = payReach(page.held, page.catalog);
  const limits = sendLimits(page.held, page.catalog);
  const anyone = rows.some((row) => row.reach === "anyone");
  const unlimited = rows.some((row) => row.reach === "anyone" || row.reach === "labeled");
  const editable = page.readOnly === null && page.governing === page.own;
  const kinds = bookLimitKinds(page.held);
  const labeled = recipientCount(page.wallet.book, kinds.length === 0 ? [RECIPIENT_KIND] : kinds, {
    scope: page.own.address,
    vault: page.wallet.vault,
  });
  const toLabeled = rows.some((row) => row.reach === "labeled");

  return (
    <>
      <Section title="Who it can pay" state={reachSentence(rows, labeled)}>
        {editable && anyone && (
          <Button
            size="sm"
            variant="secondary"
            className="self-start"
            onClick={() => page.start(LABELED_ONLY)}
          >
            Only allow sends to labeled addresses
          </Button>
        )}
        {editable && kinds.includes(null) && <AnyKindOffer />}
        {toLabeled && <LabelWait editable={page.readOnly === null} />}
      </Section>
      <Section
        title="How much can leave"
        state={
          limits.length === 0
            ? "No limit on each send."
            : limits.map((line) => (
                <span key={line} className="block">
                  {line}
                </span>
              ))
        }
      >
        <ScopeGuards label="Spending caps" scope={page.governing} />
        {editable && unlimited && (
          <Button
            size="sm"
            variant="secondary"
            className="self-start"
            onClick={() => page.start(LIMIT_SENDS)}
          >
            Limit each send
          </Button>
        )}
      </Section>
    </>
  );
}
