// A section of the scope page, named by a goal. Its state sentence shows only when the rows below
// do not already show it. `info` explains the section behind an icon beside the title.

import type { ReactNode } from "react";

import { InfoHint } from "@/InfoHint";

export function Section(props: {
  title: string;
  state?: ReactNode;
  info?: string;
  children?: ReactNode;
}) {
  return (
    <section aria-label={props.title} className="flex min-w-0 flex-col gap-xs">
      <div className="flex items-center gap-xs">
        <h2 className="type-body-lg-strong text-strong">{props.title}</h2>
        {props.info !== undefined && (
          <InfoHint label={`About: ${props.title}`}>{props.info}</InfoHint>
        )}
      </div>
      {props.state !== undefined && (
        <p className="type-body-sm text-subtle wrap-anywhere">{props.state}</p>
      )}
      {props.children}
    </section>
  );
}
