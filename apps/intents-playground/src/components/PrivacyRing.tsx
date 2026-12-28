import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import { List } from "@solana/ui/list";
import { LoadFailure } from "@/components/LoadFailure";
import { Panel } from "@/components/Panel";
import { Pending, Quiet } from "@/components/Pending";
import { TokenAmount } from "@/components/TokenAmount";
import { useRing, useShield } from "@/queries";

const SHIELDED_LAMPORTS = 1_000_000_000;
const LAMPORTS_PER_SOL = 1_000_000_000;

/// Each local wallet's private balances. A shielded spend consumes the spender's notes, so the
/// spender shields first. The deposit is public, and the transfers after it are private.
export function PrivacyRing() {
  const ring = useRing();
  const shield = useShield();
  const shielding = shield.isPending ? (shield.variables?.address ?? null) : null;

  if (ring.noRing) return null;

  return (
    <Panel className="min-w-0">
      <Card.Group>
        <Card.Title>Solana Privacy Rings</Card.Title>
        <Card.Description>
          Private balances of each local wallet in the default ring. Only the wallet's viewing key
          reads them.
        </Card.Description>
      </Card.Group>

      {ring.error !== null && (
        <LoadFailure what="The balances did not load." error={ring.error} onRetry={ring.refetch} />
      )}
      {shield.error !== null && (
        <LoadFailure
          what="The deposit did not land."
          error={shield.error}
          onRetry={() => shield.variables !== undefined && shield.mutate(shield.variables)}
        />
      )}
      {ring.isPending && <Pending>Reading notes…</Pending>}
      {ring.data?.length === 0 && <Quiet>The local wallet holds no wallets.</Quiet>}

      <List.Root aria-label="Private balances">
        {(ring.data ?? []).map((wallet) => (
          <List.Item key={wallet.address}>
            <List.Content>
              <List.Title>{wallet.name}</List.Title>
              <List.Description>
                {(wallet.lamports / LAMPORTS_PER_SOL).toLocaleString()} SOL
                {Object.entries(wallet.tokens ?? {}).map(([mint, amount]) => (
                  <span key={mint}>
                    {" "}
                    · <TokenAmount mint={mint} amount={amount} />
                  </span>
                ))}
              </List.Description>
            </List.Content>
            <List.Actions>
              <Button
                size="sm"
                variant="secondary"
                aria-label={`Shield 1 SOL for ${wallet.name}`}
                disabled={shielding !== null}
                onClick={() =>
                  shield.mutate({ address: wallet.address, lamports: SHIELDED_LAMPORTS })
                }
              >
                {shielding === wallet.address ? "Shielding…" : "Shield 1 SOL"}
              </Button>
            </List.Actions>
          </List.Item>
        ))}
      </List.Root>
    </Panel>
  );
}
