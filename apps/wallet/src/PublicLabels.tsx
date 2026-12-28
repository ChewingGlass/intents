import { RiEyeLine } from "@remixicon/react";
import { Alert } from "@solana/ui/alert";

/// The interface that writes a label into the owner's book.
export const LABELS_ADD = "chewing.glass/labels.add";

/// The book lives onchain so that the registry can check each label against the address it names.
/// That makes every label readable by anyone.
export function PublicLabels() {
  return (
    <Alert.Root tone="warning">
      <RiEyeLine aria-hidden />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <Alert.Title>Anyone can see your contacts</Alert.Title>
        <Alert.Description>
          Contact names are public on Solana. Do not use a name that shows who a person is.
        </Alert.Description>
      </div>
    </Alert.Root>
  );
}
