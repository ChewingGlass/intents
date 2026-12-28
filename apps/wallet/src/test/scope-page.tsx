// The scope page for tests: a bunker whose own scope the test states, over the test catalog. A
// test mocks `@/devnet/governing-scope`, `@/devnet/catalog` and the devnet reads, and renders with
// `renderScopePage`.

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import type { WalletState } from "@/data";
import { ScopePage } from "@/Scope";
import { installDomStubs } from "@/test/dom";
import { testWallet } from "@/test/wallet";

export function renderScopePage(wallet: Partial<WalletState> = {}) {
  installDomStubs();
  render(
    <QueryClientProvider client={new QueryClient()}>
      <ScopePage
        wallet={testWallet(wallet)}
        onLanded={() => undefined}
        onOpened={() => undefined}
      />
    </QueryClientProvider>
  );
}

export const STORY_BOX = "What do you want this bunker to do or not do?";

/// Writes `text` in the story box.
export function tellStory(text: string) {
  fireEvent.change(screen.getByLabelText(STORY_BOX), { target: { value: text } });
}

/// Writes `text` in the story box and opens the review of the text that the owner signs.
export function reviewStory(text: string) {
  tellStory(text);
  fireEvent.click(screen.getByRole("button", { name: "Review this change" }));
  fireEvent.click(screen.getByRole("button", { name: "Review and sign" }));
}
