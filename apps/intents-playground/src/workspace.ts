// What the workspace shows: the interface and implementation that the person chose, and the intent
// and plan request that the form writes. `App` renders them.

import type {
  Input,
  InterfaceDocument,
  ListedImplementation,
  ListedInterface,
  Registry,
} from "@intents/client/service";
import type { ChainSource } from "@intents/command/chain";
import { useMemo, useState } from "react";
import type { Wallet } from "@/api";
import { type Chaining, type EarlierIntent, useChaining } from "@/chained";
import { matchPayers } from "@/held";
import { type FormValues, intentInputs, intentJson, type Output, planRequest } from "@/intent";
import { entryKind, type Suggestion } from "@/labels";
import {
  useConnectedWallet,
  useInterfaceForm,
  useInterfaceVersion,
  useMatches,
  useSuggestions,
} from "@/queries";
import { interfaceHash, interfaceOfHash } from "@/routes";

/// The interface that the page opens on, when the registry lists it with a version.
const FIRST_INTERFACE = "solana.org/token.transfer";

/// The interface that the person chose, else the one that the page's link names, else
/// `FIRST_INTERFACE`, else the first one with a version. A choice writes its link into the hash.
export function useSelection(registry: Registry | undefined) {
  const [chosenInterface, setChosenInterface] = useState<string | null>(null);
  const [linked] = useState(() => interfaceOfHash(location.hash));
  const [pinned, setPinned] = useState<string | null>(null);
  const [showUnapproved, setShowUnapproved] = useState(false);

  const versioned = registry?.interfaces.filter((listed) => listed.shown !== null) ?? [];
  const selectedInterface =
    chosenInterface ??
    registry?.interfaces.find((listed) => listed.id === linked)?.address ??
    (versioned.find((listed) => listed.id === FIRST_INTERFACE) ?? versioned[0])?.address ??
    null;
  const listed = registry?.interfaces.find((entry) => entry.address === selectedInterface) ?? null;

  const selectInterface = (address: string, implementation: string | null) => {
    setChosenInterface(address);
    setPinned(implementation);
    const id = registry?.interfaces.find((entry) => entry.address === address)?.id;
    if (id !== undefined) history.replaceState(null, "", interfaceHash(id));
  };
  const selectImplementation = (implementation: ListedImplementation) => {
    const interfaceAddress = registry?.interfaces.find(
      (entry) => entry.id === implementation.interface
    )?.address;
    if (interfaceAddress !== undefined) selectInterface(interfaceAddress, implementation.id);
    if (!implementation.approved) setShowUnapproved(true);
  };

  return {
    selectedInterface,
    listed,
    pinned,
    setPinned,
    showUnapproved,
    setShowUnapproved,
    selectInterface,
    selectImplementation,
  };
}

/// What the form of `listed` holds, the implementations that fit it, and the plan request.
export function useIntentRequest(
  listed: ListedInterface | null,
  wallets: Wallet[],
  pinned: string | null,
  showUnapproved: boolean,
  output: Output
) {
  const [earlier, setEarlier] = useState<EarlierIntent[]>([]);
  const [edits, setEdits] = useState<Record<string, FormValues>>({});
  const [chosenFeePayer, setChosenFeePayer] = useState<string | null>(null);
  const interfaceId = listed?.id ?? null;
  const documentRead = useInterfaceForm(interfaceId, listed?.shown ?? null);
  const document = documentRead.data ?? null;
  const definition = useInterfaceVersion(interfaceId, listed?.shown ?? null).data?.document ?? null;
  const suggestions = useSuggestions(document?.suggestions ?? null);

  // A new interface's form starts from defaults that work, and keeps what the user changed in it.
  const values = useMemo(
    () =>
      document === null
        ? {}
        : { ...defaults(document, wallets, suggestions), ...edits[interfaceId ?? ""] },
    [document, wallets, suggestions, edits, interfaceId]
  );

  const chaining = useChaining(definition, values, earlier);
  const feePayer = chosenFeePayer ?? walletNamed(wallets, "alice");

  const matches = useMatches(
    interfaceId,
    listed?.shown ?? null,
    document === null
      ? null
      : {
          inputs: intentInputs(document, values, pickedAs(chaining.picked, minimumOf)),
          ...matchPayers(feePayer),
          all: showUnapproved,
        }
  );
  const candidates = matches.data ?? null;
  const selected =
    candidates?.find((candidate) => candidate.id === pinned) ??
    candidates?.find((candidate) => candidate.status === "applies") ??
    null;

  const inputs =
    document === null ? {} : intentInputs(document, values, pickedAs(chaining.picked, readingOf));
  const intent = listed === null ? {} : intentJson(listed, inputs, selected);
  const frozen = selected?.recipe === "remote transaction";
  const before = document?.read === true ? [] : earlier.map((member) => member.intent);
  const reviewer = useConnectedWallet()?.account.address ?? null;
  const request = planRequest([...before, intent], feePayer, output, frozen, reviewer);
  const addIntent =
    definition === null || document?.read !== false || selected === null || frozen
      ? null
      : () => setEarlier([...earlier, { definition, inputs, intent }]);

  const setValue = (name: string, value: string) =>
    setEdits((previous) => ({
      ...previous,
      [interfaceId ?? ""]: { ...previous[interfaceId ?? ""], [name]: value },
    }));

  return {
    document,
    documentRead,
    suggestions,
    values,
    setValue,
    feePayer,
    setFeePayer: setChosenFeePayer,
    matches,
    candidates,
    selected,
    request,
    earlier,
    chaining,
    addIntent,
    removeLastIntent: () => setEarlier(earlier.slice(0, -1)),
  };
}

/// The value of each picked input: the reference in a plan, or the source's minimum in a match,
/// which reads one intent alone.
const pickedAs = (picked: Chaining["picked"], value: (source: ChainSource) => unknown) =>
  Object.fromEntries(Object.entries(picked).map(([input, source]) => [input, value(source)]));

const readingOf = ({ from }: ChainSource) => ({ from });
const minimumOf = ({ minimum }: ChainSource) => minimum;

function walletNamed(wallets: Wallet[], name: string): string {
  return wallets.find((wallet) => wallet.name === name)?.address ?? wallets[0]?.address ?? "";
}

/// A first intent that works: the connected wallet, else the treasury, sends one unit of the list's
/// first mint to bob, or deposits it in the list's first vault. An integer starts at 1. A stated
/// intent, bytes and text start empty. An input that the suggestions offer starts at their first.
/// An organization orders its list, so its first entries are the ones that its first intents take.
function defaults(
  document: InterfaceDocument,
  wallets: Wallet[],
  suggestions: Suggestion[] | null
): FormValues {
  const mine = wallets.find((wallet) => wallet.mine === true);
  const suggested = (input: Input): string | undefined =>
    (suggestions ?? []).find((entry) => entry.kind === entryKind(input))?.address;
  const value = (input: Input): string => {
    if (input.optional) return "";
    const first = suggested(input);
    if (first !== undefined) return first;
    if (input.type === "address" && input.signer)
      return mine?.address ?? walletNamed(wallets, "treasury");
    if (input.type === "address") return walletNamed(wallets, "bob");
    if (/^u\d+$/.test(input.type)) return "1";

    return "";
  };

  return Object.fromEntries(document.inputs.map((input) => [input.name, value(input)]));
}
