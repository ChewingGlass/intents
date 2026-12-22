import type { EarlierIntent } from "@/chained";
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
    <div className="card f-section">
      <div className="section-title">Plan</div>
      {earlier.map((member, position) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: an intent's position in the plan is its identity.
        <div key={position} className="data-row">
          <span className="dr-label">Intent {position + 1}</span>
          <span className="dr-value">
            {rendered?.intents[position]?.display ?? member.definition.id}
          </span>
        </div>
      ))}
      <div className="section-sub">
        The form below is intent {earlier.length + 1}. One transaction runs every intent of the plan
        in order.
      </div>
      <div className="console-actions">
        <button
          type="button"
          className="btn btn-sec-sm"
          disabled={onAdd === null}
          onClick={() => onAdd?.()}
        >
          Add an intent after this one
        </button>
        {earlier.length > 0 && (
          <button type="button" className="btn btn-sec-sm" onClick={onRemoveLast}>
            Remove intent {earlier.length}
          </button>
        )}
      </div>
    </div>
  );
}
