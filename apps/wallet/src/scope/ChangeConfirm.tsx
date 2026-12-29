// The confirmation of one scope change: its consequence, its cost and its timing, then the review
// of the text that the owner signs. Every control of the scope page ends here. A change that would
// strand the bunker shows why and offers no review.

import { RiAlertFill } from "@remixicon/react";
import { Alert } from "@solana/ui/alert";
import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { useState } from "react";

import type { Landed } from "@/data";
import { useRentExemption } from "@/devnet/queries";
import { ENTRY_LENGTH } from "@/devnet/scope";
import type { CurrentScope, ScopeEdit } from "@/devnet/scope-edit";
import { useSession } from "@/devnet/session-context";
import { changeTerms } from "@/model/change-terms";
import { Panel } from "@/Panel";
import { Warning } from "@/ScopeSettings";
import { changeOutcome } from "./change-outcome";
import { ScopeReview } from "./ScopeReview";
import { useScopePage } from "./scope-page-context";

/// A change that a control of the page proposes. `effect` says what it does, in plain words.
export interface ProposedChange {
  title: string;
  edits: ScopeEdit[];
  effect: readonly string[];
}

export function ChangeConfirm(props: {
  change: ProposedChange;
  scope: CurrentScope;
  onLanded: (landed: Landed) => void;
  onClose: () => void;
}) {
  const { change } = props;
  const [reviewing, setReviewing] = useState(false);
  const entryRent = useRentExemption(ENTRY_LENGTH).data;
  const terms = changeTerms(change.edits, props.scope, entryRent);
  const outcome = changeOutcome(useScopePage(), useSession(), change.edits);
  const stranding = outcome?.kind === "stranding" ? outcome.reason : null;
  const oneWay = outcome?.kind === "oneWay";
  const undo = oneWay ? "This cannot be undone." : terms.undo;
  const warnings = oneWay ? [] : terms.warnings;

  return (
    <Panel
      size="sm"
      variant="elevated"
      className="min-w-0"
      render={<section aria-label={change.title} />}
    >
      <Card.Title className="wrap-anywhere">{change.title}</Card.Title>
      {change.effect.map((line) => (
        <Card.Description key={line} className="wrap-anywhere">
          {line}
        </Card.Description>
      ))}
      {warnings.map((warning) => (
        <Alert.Root key={warning} tone="danger">
          <RiAlertFill aria-hidden />
          <Alert.Description>{warning}</Alert.Description>
        </Alert.Root>
      ))}
      {terms.problem !== null && <Warning>{terms.problem}</Warning>}
      {stranding !== null && (
        <Alert.Root tone="danger">
          <RiAlertFill aria-hidden />
          <Alert.Description>{stranding}</Alert.Description>
        </Alert.Root>
      )}
      {terms.problem === null && stranding === null && (
        <Card.Description>
          {[terms.cost, terms.timing, undo].filter((line) => line !== null).join(" ")}
        </Card.Description>
      )}
      {reviewing ? (
        <ScopeReview
          action={{ edits: change.edits }}
          delayed={terms.delayed}
          landed={terms.delayed === null ? change.title : `Started: ${change.title}`}
          onLanded={props.onLanded}
          onCancel={() => setReviewing(false)}
          onDone={props.onClose}
        />
      ) : (
        <div className="flex flex-wrap gap-2xs">
          <Button
            size="sm"
            disabled={terms.problem !== null || stranding !== null}
            onClick={() => setReviewing(true)}
          >
            Review and sign
          </Button>
          <Button size="sm" variant="secondary" onClick={props.onClose}>
            Back
          </Button>
        </div>
      )}
    </Panel>
  );
}
