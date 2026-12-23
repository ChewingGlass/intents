import type { OutputReference } from "@intents/client/service";
import type { ChainSource } from "@intents/command/chain";
import { words } from "@intents/command/model/inputs";
import { shortAddress } from "@/known";
import { nameOf } from "@/names";
import { useListEntries } from "@/queries";

interface Props {
  input: string;
  sources: readonly ChainSource[];
  picked: ChainSource | null;
  onPick: (from: OutputReference | null) => void;
}

/// Where an amount comes from: the person types it, or an earlier intent adds it.
export function ChainField({ input, sources, picked, onPick }: Props) {
  const entries = useListEntries();
  const label = ({ from, mint }: ChainSource) => {
    const output = words(from.output);
    const unit = mint === null ? output : (nameOf(mint, [], entries) ?? shortAddress(mint));

    return `All ${unit} from intent ${from.intent + 1} (${output})`;
  };

  return (
    <>
      <select
        className="select"
        aria-label={`Source of ${input}`}
        value={picked === null ? "typed" : sources.indexOf(picked)}
        onChange={(event) => onPick(sources[Number(event.target.value)]?.from ?? null)}
      >
        <option value="typed">Type an amount</option>
        {sources.map((source, position) => (
          <option key={`${source.from.intent}/${source.from.output}`} value={position}>
            {label(source)}
          </option>
        ))}
      </select>
      {picked !== null && (
        <div className="input-hint">
          The registry puts in what intent {picked.from.intent + 1} adds when the transaction lands.
          The text names the source and states no number.
        </div>
      )}
    </>
  );
}
