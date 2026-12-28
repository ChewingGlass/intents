import { parseWhole } from "@intents/client/decimal";
import { Button } from "@solana/ui/button";
import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { useState } from "react";
import { ChoiceSelect } from "@/components/ChoiceSelect";
import { Quiet } from "@/components/Pending";
import { lifetimeProblem, settingsRuns } from "@/settings-run";

const PRESETS = [
  { seconds: 60, label: "1 minute" },
  { seconds: 300, label: "5 minutes" },
  { seconds: 900, label: "15 minutes" },
  { seconds: 3600, label: "1 hour" },
  { seconds: 86400, label: "24 hours" },
];

const CUSTOM = "custom";
const DEFAULT_LIFETIME_SECONDS = 3600;

/// The Vector wallet's own scope: its message lifetime, and access for chewing.glass intents.
export function BunkerSettings() {
  const [draft, setDraft] = useState<string | null>(null);
  const value = draft ?? String(DEFAULT_LIFETIME_SECONDS);
  const typed = parseWhole(value);
  const problem =
    typed.kind === "empty"
      ? `A lifetime is required. The default is ${DEFAULT_LIFETIME_SECONDS} seconds.`
      : lifetimeProblem(typed.kind === "valid" ? Number(typed.text) : Number.NaN);

  return (
    <div className="flex flex-col gap-sm">
      <LifetimeInput value={value} onChange={setDraft} />
      <Quiet>Changes require your text signature.</Quiet>
      {problem !== null && <p className="type-body-xs text-danger">{problem}</p>}
      <div className="flex flex-wrap gap-xs">
        <Button
          size="sm"
          variant="secondary"
          disabled={problem !== null}
          onClick={() => {
            if (typed.kind === "valid")
              settingsRuns.start({ kind: "lifetime", seconds: Number(typed.text) });
            setDraft(null);
          }}
        >
          Save message lifetime
        </Button>
        <Button
          size="sm"
          variant="secondary"
          onClick={() => settingsRuns.start({ kind: "allowPlayground" })}
        >
          Allow chewing.glass intents
        </Button>
      </div>
    </div>
  );
}

function LifetimeInput({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  const [custom, setCustom] = useState(false);
  const selected =
    custom || !PRESETS.some((preset) => String(preset.seconds) === value) ? CUSTOM : value;

  return (
    <>
      <ChoiceSelect
        label="Maximum message lifetime"
        choices={[
          ...PRESETS.map((preset) => ({ label: preset.label, value: String(preset.seconds) })),
          { label: "Custom", value: CUSTOM },
        ]}
        value={selected}
        onChange={(next) => {
          setCustom(next === CUSTOM);
          if (next !== CUSTOM) onChange(next);
        }}
      />
      {selected === CUSTOM && (
        <Field.Root>
          <Field.Label>Seconds</Field.Label>
          <Input
            type="number"
            min="1"
            max="4294967295"
            step="1"
            value={value}
            onChange={(event) => onChange(event.target.value)}
          />
        </Field.Root>
      )}
    </>
  );
}
