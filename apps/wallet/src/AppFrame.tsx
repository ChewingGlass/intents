// The frame of a connected wallet. A wide screen shows the sidebar, the page and the composer side
// by side, and the page scrolls on its own. A narrow screen shows a top bar, the page, and a bar of
// pages fixed to the bottom. The composer keeps one place in the tree at every width, so a change
// of width keeps the command that it holds.

import type { ReactNode } from "react";

const PAGE_PADDING =
  "flex min-w-0 flex-1 flex-col gap-xl pt-[calc(2*var(--padding-xs))] pb-(--layout-app-section-y) ps-[max(var(--layout-margin),env(safe-area-inset-left,0px))] pe-[max(var(--layout-margin),env(safe-area-inset-right,0px))] max-md:pt-xs max-md:ps-[max(16px,env(safe-area-inset-left,0px))] max-md:pe-[max(16px,env(safe-area-inset-right,0px))]";

export function AppFrame(props: {
  wide: boolean;
  /// While the composer's sheet covers the page, nothing behind it takes the focus.
  sheetOpen: boolean;
  /// The sidebar on a wide screen, the top bar on a narrow one.
  navigation: ReactNode;
  /// Shown on a narrow screen only.
  bottomNav: ReactNode;
  composer: ReactNode;
  children: ReactNode;
}) {
  const { wide, sheetOpen } = props;

  return (
    <div
      className={
        wide ? "flex h-dvh overflow-hidden" : "flex min-h-dvh flex-col pb-(--layout-bottom-nav-h)"
      }
    >
      <div inert={sheetOpen} className="contents">
        {props.navigation}
      </div>
      <main inert={sheetOpen} className={`${PAGE_PADDING} ${wide ? "h-dvh overflow-y-auto" : ""}`}>
        {props.children}
      </main>
      {props.composer}
      {!wide && (
        <div inert={sheetOpen} className="contents">
          {props.bottomNav}
        </div>
      )}
    </div>
  );
}
