import { parseWhole } from "@intents/client/decimal";
import { useState } from "react";
import type { Bunker } from "@/bunker";
import { lifetimeProblem, settingsRuns } from "@/settings-run";

const PRESETS = [
  { seconds: 60, label: "1 minute" },
  { seconds: 300, label: "5 minutes" },
  { seconds: 900, label: "15 minutes" },
  { seconds: 3600, label: "1 hour" },
  { seconds: 86400, label: "24 hours" },
];

const DEFAULT_LIFETIME_SECONDS = 3600;

/// The Vector wallet's own scope: its message lifetime, and access for chewing.glass intents. A
/// shared scope has another authority, so the wallet's system wallet cannot change it.
export function BunkerSettings({ bunker }: { bunker: Bunker }) {
  const [draft, setDraft] = useState<string | null>(null);
  const value = draft ?? String(DEFAULT_LIFETIME_SECONDS);
  const typed = parseWhole(value);
  const problem =
    typed.kind === "empty"
      ? `A lifetime is required. The default is ${DEFAULT_LIFETIME_SECONDS} seconds.`
      : lifetimeProblem(typed.kind === "valid" ? Number(typed.text) : Number.NaN);

  if (bunker.scopeKind !== "own") {
    return (
      <div className="section-sub">
        The wallet's scope is shared, so its owner cannot change it here.
      </div>
    );
  }

  return (
    <div className="bunker-settings">
      <LifetimeInput value={value} disabled={false} onChange={setDraft} />
      <div className="section-sub">Changes require your text signature.</div>
      {problem !== null && <div className="input-hint error-text">{problem}</div>}
      <button
        type="button"
        className="btn btn-sec-sm"
        disabled={problem !== null}
        onClick={() => {
          if (typed.kind === "valid")
            settingsRuns.start({ kind: "lifetime", seconds: Number(typed.text) });
          setDraft(null);
        }}
      >
        Save message lifetime
      </button>
      <button
        type="button"
        className="btn btn-sec-sm"
        onClick={() => settingsRuns.start({ kind: "allowPlayground" })}
      >
        Allow chewing.glass intents
      </button>
    </div>
  );
}

function LifetimeInput({
  value,
  disabled,
  onChange,
}: {
  value: string;
  disabled: boolean;
  onChange: (value: string) => void;
}) {
  const [custom, setCustom] = useState(false);
  const selected =
    custom || !PRESETS.some((preset) => String(preset.seconds) === value) ? "custom" : value;

  return (
    <>
      <label className="form-label" htmlFor="bunker-message-age">
        Maximum message lifetime
      </label>
      <select
        id="bunker-message-age"
        className="select"
        value={selected}
        disabled={disabled}
        onChange={(event) => {
          setCustom(event.target.value === "custom");
          if (event.target.value !== "custom") onChange(event.target.value);
        }}
      >
        {PRESETS.map((preset) => (
          <option key={preset.seconds} value={preset.seconds}>
            {preset.label}
          </option>
        ))}
        <option value="custom">Custom</option>
      </select>
      {selected === "custom" && (
        <label className="form-label">
          Seconds
          <input
            className="input"
            type="number"
            min="1"
            max="4294967295"
            step="1"
            value={value}
            disabled={disabled}
            onChange={(event) => onChange(event.target.value)}
          />
        </label>
      )}
    </>
  );
}
