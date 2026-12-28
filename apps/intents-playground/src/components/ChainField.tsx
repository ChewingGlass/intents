import type { OutputReference } from "@intents/client/service";
import type { ChainSource } from "@intents/command/chain";
import { words } from "@intents/command/model/inputs";
import { Field } from "@solana/ui/field";
import { ChoiceSelect } from "@/components/ChoiceSelect";
import { shortAddress } from "@/known";
import { nameOf } from "@/names";
import { useListEntries } from "@/queries";

interface Props {
  input: string;
  sources: readonly ChainSource[];
  picked: ChainSource | null;
  onPick: (from: OutputReference | null) => void;
}

const TYPED = "typed";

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
      <ChoiceSelect
        ariaLabel={`Source of ${input}`}
        choices={[
          { label: "Type an amount", value: TYPED },
          ...sources.map((source, position) => ({ label: label(source), value: String(position) })),
        ]}
        value={picked === null ? TYPED : String(sources.indexOf(picked))}
        onChange={(value) => onPick(sources[Number(value)]?.from ?? null)}
      />
      {picked !== null && (
        <Field.Description>
          The registry puts in what intent {picked.from.intent + 1} adds when the transaction lands.
          The text names the source and states no number.
        </Field.Description>
      )}
    </>
  );
}
