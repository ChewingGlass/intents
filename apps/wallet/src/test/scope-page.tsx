// The scope page for tests: a bunker whose own scope the test states, over the test catalog, with
// every published definition offered. A test mocks `@/devnet/governing-scope`, `@/devnet/catalog`
// and the devnet reads, and renders with `renderScopePage`.

import { OFFERED } from "@intents/command/test/definitions";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import type { WalletState } from "@/data";
import { registryValues } from "@/model/registry-values";
import { ScopePage } from "@/Scope";
import { CATALOG } from "@/test/catalog";
import { installDomStubs } from "@/test/dom";
import { OWN_SCOPE } from "@/test/scope-view";
import { testWallet } from "@/test/wallet";

export function renderScopePage(wallet: Partial<WalletState> = {}) {
  installDomStubs();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ScopePage
        wallet={testWallet({
          offered: { ...OFFERED, named: registryValues(CATALOG) },
          ownScope: OWN_SCOPE.address,
          ...wallet,
        })}
        onLanded={() => undefined}
        onOpened={() => undefined}
      />
    </QueryClientProvider>
  );
}

export const SCOPE_BAR = "What do you want this bunker to do or not do?";

const bar = () => screen.getByRole("combobox", { name: SCOPE_BAR }) as HTMLTextAreaElement;

/// The text of the scope page's bar.
export const barText = () => bar().value;

/// Writes `text` in the scope page's bar.
export function typeInBar(text: string) {
  fireEvent.change(bar(), { target: { value: text } });
}
