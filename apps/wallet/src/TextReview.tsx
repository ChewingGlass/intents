// The text of one action, planned by the service and checked by the page, and the button that signs
// it. The owner signs only the text shown here.

import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { DelayNotice } from "@/DelayNotice";
import { type Landed, landedOnDevnet } from "@/data";
import { isPreviewExpired } from "@/devnet/errors";
import { afterDelayedText, guardScheduleKey } from "@/devnet/guard-schedule";
import type { Planned } from "@/devnet/intent";
import type { Session } from "@/devnet/session";
import { useSession } from "@/devnet/session-context";
import { alsoRunsNotes } from "@/model/also-runs";
import { canSign, changedLines } from "@/model/validity";
import { rememberSigned } from "@/model/version-notices";
import { OneWayNotice } from "@/OneWayWarning";
import { PreviewNotices } from "@/PreviewNotices";
import { TextBox } from "@/SignedText";
import { TransactionFailure } from "@/TransactionFailure";
import { RefreshButton, RefreshedChanges, useValidity, ValidityNote } from "@/Validity";

export interface ReviewedText {
  planned: Planned;
  /** What the owner reads above the text. */
  lead: string;
  /** The title of the landed action in the activity. */
  landed: string;
}

interface Props<Text extends ReviewedText> {
  queryKey: readonly unknown[];
  plan: () => Promise<Text>;
  /** Signs the text and answers the signature of the landed transaction. */
  land: (planned: Planned) => Promise<string>;
  refusedLead: string;
  failedLead: string;
  onLanded: (landed: Landed, text: Text) => void;
  onCancel: () => void;
  /// The account that signs, when it is not the page's own.
  session?: Session;
}

export function TextReview<Text extends ReviewedText>(props: Props<Text>) {
  const current = useSession();
  const session = props.session ?? current;
  const queryClient = useQueryClient();
  const reviewed = useQuery({
    queryKey: props.queryKey,
    queryFn: props.plan,
    staleTime: 0,
    gcTime: 0,
    retry: false,
  });
  const [refreshedFrom, setRefreshedFrom] = useState<{ text: string; expiresAt: number } | null>(
    null
  );
  const signing = useMutation({
    mutationFn: async (text: Text) => {
      const signature = await props.land(text.planned);
      rememberSigned(text.planned.preview);
      afterDelayedText(text.planned, session, text.landed);
      void queryClient.invalidateQueries({ queryKey: guardScheduleKey(session.wallet.vault) });

      return { text, signature };
    },
    onSuccess: ({ text, signature }) =>
      props.onLanded(landedOnDevnet(text.landed, signature), text),
  });

  const lapsed = signing.isError && isPreviewExpired(signing.error);
  const validity = useValidity(reviewed.data?.planned.serviceChosen.expiresAt ?? null, {
    refreshing: refreshedFrom !== null && reviewed.isFetching,
    lateSignature: lapsed,
  });

  if (reviewed.isPending) return <p className="type-body-xs text-subtle">Preparing the message…</p>;
  if (reviewed.isError)
    return (
      <>
        <TransactionFailure error={reviewed.error} lead={props.refusedLead} />
        <Button className="self-start" variant="ghost" size="sm" onClick={props.onCancel}>
          Close
        </Button>
      </>
    );

  const { text, preview, serviceChosen, oneWay } = reviewed.data.planned;
  // After a failure, the notices follow it, because a newer version can be the fix.
  const notices = <PreviewNotices facts={preview} />;
  const refresh = () => {
    setRefreshedFrom({ text: text.text, expiresAt: serviceChosen.expiresAt });
    signing.reset();
    void reviewed.refetch();
  };

  return (
    <div className="flex min-w-0 flex-col gap-xs">
      <Card.Description>{reviewed.data.lead}</Card.Description>
      <DelayNotice planned={reviewed.data.planned} action={reviewed.data.landed} />
      {oneWay !== undefined && <OneWayNotice change={oneWay} />}
      <TextBox text={text.text} />
      <RefreshedChanges
        changes={
          refreshedFrom !== null && serviceChosen.expiresAt !== refreshedFrom.expiresAt
            ? changedLines(refreshedFrom.text, text.text)
            : null
        }
      />
      {alsoRunsNotes(preview.alsoRuns).map((note) => (
        <Card.Description key={note}>{note}</Card.Description>
      ))}
      {!(signing.isError && !lapsed) && notices}
      {signing.isError && !lapsed && (
        <>
          <TransactionFailure error={signing.error} lead={props.failedLead} />
          {notices}
        </>
      )}
      {validity !== null && <ValidityNote validity={validity} />}
      <div className="flex gap-2xs">
        {validity?.kind !== "expired" && (
          <Button
            size="sm"
            loading={signing.isPending}
            disabled={validity === null || !canSign(validity)}
            onClick={() => signing.mutate(reviewed.data)}
          >
            Sign
          </Button>
        )}
        {(validity?.kind === "expired" || signing.isError) && <RefreshButton onRefresh={refresh} />}
        <Button size="sm" variant="ghost" disabled={signing.isPending} onClick={props.onCancel}>
          Cancel
        </Button>
      </div>
    </div>
  );
}
