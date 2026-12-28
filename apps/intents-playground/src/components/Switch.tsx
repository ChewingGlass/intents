import { Field } from "@solana/ui/field";
import { Switch as Toggle } from "@solana/ui/switch";

/// A labelled toggle, with a line that says what it does.
export function Switch(props: {
  label: string;
  sub?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <Field.Root className="flex-row items-start justify-between gap-lg">
      <div className="flex min-w-0 flex-col gap-xs">
        <Field.Label>{props.label}</Field.Label>
        {props.sub !== undefined && <Field.Description>{props.sub}</Field.Description>}
      </div>
      <Toggle.Root checked={props.checked} onCheckedChange={props.onChange}>
        <Toggle.Thumb />
      </Toggle.Root>
    </Field.Root>
  );
}
