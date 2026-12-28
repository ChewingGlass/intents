import { Select } from "@solana/ui/select";
import type { ReactNode } from "react";

export interface Choice {
  label: string;
  value: string;
}

interface Props {
  choices: Choice[];
  value: string;
  onChange: (value: string) => void;
  /// A visible label, or `ariaLabel` when the row around it names the choice.
  label?: ReactNode;
  ariaLabel?: string;
  disabled?: boolean;
  /// What the trigger shows while the value is none of the choices.
  placeholder?: string;
}

/// A choice of one value from a short list.
export function ChoiceSelect(props: Props) {
  return (
    <Select.Root
      items={props.choices}
      value={props.choices.some((choice) => choice.value === props.value) ? props.value : null}
      disabled={props.disabled ?? false}
      onValueChange={(value) => {
        if (typeof value === "string") props.onChange(value);
      }}
    >
      <div className="flex min-w-0 flex-col gap-xs">
        {props.label !== undefined && <Select.Label>{props.label}</Select.Label>}
        <Select.Trigger aria-label={props.ariaLabel}>
          <Select.Value placeholder={props.placeholder ?? "Choose one"} />
          <Select.Icon />
        </Select.Trigger>
      </div>
      <Select.Portal>
        <Select.Positioner>
          <Select.Popup>
            <Select.ScrollUpArrow />
            <Select.List>
              {props.choices.map((choice) => (
                <Select.Item key={choice.value} value={choice.value}>
                  <Select.ItemIndicator />
                  <Select.ItemText>{choice.label}</Select.ItemText>
                </Select.Item>
              ))}
            </Select.List>
            <Select.ScrollDownArrow />
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  );
}
