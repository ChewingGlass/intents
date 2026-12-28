import { Field } from "@solana/ui/field";
import { Input } from "@solana/ui/input";
import { useState } from "react";
import type { Wallet } from "@/api";
import { ChoiceSelect } from "@/components/ChoiceSelect";
import { feePayerHolds } from "@/held";

/// The value of the choice that lets the person type an address.
const TYPED = "typed";

/// Who pays the fee: a wallet that the page knows, or an address that the person types. A page
/// without wallets, such as the hosted registry, takes a typed address.
export function FeePayerField(props: {
  wallets: Wallet[];
  value: string;
  onChange: (value: string) => void;
}) {
  const known = props.wallets.some((wallet) => wallet.address === props.value);
  const [typing, setTyping] = useState(false);
  const showText = typing || (props.value !== "" && !known) || props.wallets.length === 0;
  const [problem] = feePayerHolds(props.value);

  return (
    <Field.Root invalid={props.value !== "" && problem !== undefined}>
      <Field.Label>Fee payer</Field.Label>
      {props.wallets.length === 0 && (
        <Field.Description>
          Type an address, or connect a wallet. The plan reads the account and spends nothing until
          a wallet signs.
        </Field.Description>
      )}
      {props.wallets.length > 0 && (
        <ChoiceSelect
          ariaLabel="Fee payer"
          placeholder="Choose who pays the fee"
          choices={[
            ...props.wallets.map((wallet) => ({ label: wallet.name, value: wallet.address })),
            { label: "Other address", value: TYPED },
          ]}
          value={showText ? TYPED : props.value}
          onChange={(next) => {
            setTyping(next === TYPED);
            props.onChange(next === TYPED ? "" : next);
          }}
        />
      )}
      {showText && (
        <Input
          aria-label="Fee payer address"
          placeholder="Base58 address"
          value={props.value}
          onChange={(event) => props.onChange(event.target.value)}
        />
      )}
      <Field.Error match={props.value !== "" && problem !== undefined}>{problem?.text}</Field.Error>
    </Field.Root>
  );
}
