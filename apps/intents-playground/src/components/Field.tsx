import type { Wallet } from "@/api";
import { ChoiceSelect } from "@/components/ChoiceSelect";

/// A choice of a wallet by its address.
export function WalletSelect(props: {
  label: string;
  value: string;
  wallets: Wallet[];
  onChange: (value: string) => void;
}) {
  return (
    <ChoiceSelect
      label={props.label}
      choices={props.wallets.map((wallet) => ({ label: wallet.name, value: wallet.address }))}
      value={props.value}
      onChange={props.onChange}
    />
  );
}
