import { Button } from "@solana/ui/button";
import { Card } from "@solana/ui/card";
import type { EarlierIntent } from "@/chained";
import { Panel } from "@/components/Panel";
import { Row, Rows } from "@/components/Plan";
import type { Rendered } from "@/rendered";

interface Props {
  earlier: readonly EarlierIntent[];
  rendered: Rendered | null;
  /// `null` when the form's intent cannot stand before another one.
  onAdd: (() => void) | null;
  onRemoveLast: () => void;
}

/// The intents that the plan runs before the form's intent, in order. Only the last one can go,
/// because a later one can read an earlier one by its position.
export function EarlierIntents({ earlier, rendered, onAdd, onRemoveLast }: Props) {
  return (
    <Panel className="min-w-0">
      <Card.Title>Plan</Card.Title>
      {earlier.length > 0 && (
        <Rows label="Earlier intents">
          {earlier.map((member, position) => (
            <Row
              // biome-ignore lint/suspicious/noArrayIndexKey: an intent's position in the plan is its identity.
              key={position}
              label={`Intent ${position + 1}`}
              value={rendered?.intents[position]?.display ?? member.definition.id}
            />
          ))}
        </Rows>
      )}
      <Card.Description>
        The form below is intent {earlier.length + 1}. One transaction runs every intent of the plan
        in order.
      </Card.Description>
      <div className="flex flex-wrap gap-xs">
        <Button size="sm" variant="secondary" disabled={onAdd === null} onClick={() => onAdd?.()}>
          Add an intent after this one
        </Button>
        {earlier.length > 0 && (
          <Button size="sm" variant="secondary" onClick={onRemoveLast}>
            Remove intent {earlier.length}
          </Button>
        )}
      </div>
    </Panel>
  );
}
