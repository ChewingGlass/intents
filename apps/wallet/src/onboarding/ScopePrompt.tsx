import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { useState } from "react";
import { DEFAULT_WALLET_SCOPE } from "@/devnet/new-wallet";
import type { NewWalletScope } from "@/devnet/scope-choice";
import { isComplete, ScopeChoice } from "@/onboarding/ScopeChoice";
import { Panel } from "@/Panel";

/// Asks for the scope of the first account of a connected owner. The default is selected, so one
/// click opens the bunker.
export function ScopePrompt(props: { onChoose: (scope: NewWalletScope) => void }) {
  const [scope, setScope] = useState<NewWalletScope>(DEFAULT_WALLET_SCOPE);

  return (
    <Panel variant="elevated" size="sm" aria-label="Open your bunker">
      <Card.Title>Open your bunker</Card.Title>
      <Card.Description>
        Your wallet has no bunker yet. A custom list of entries needs one more approval.
      </Card.Description>
      <ScopeChoice value={scope} disabled={false} onChange={setScope} />
      <Button
        className="self-start"
        disabled={!isComplete(scope)}
        onClick={() => props.onChoose(scope)}
      >
        Open bunker
      </Button>
    </Panel>
  );
}
