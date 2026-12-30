// A section of the scope page, named by a goal, with its current state in one sentence.

import type { ReactNode } from "react";

export function Section(props: { title: string; state: ReactNode; children?: ReactNode }) {
  return (
    <section aria-label={props.title} className="flex min-w-0 flex-col gap-xs">
      <h2 className="type-body-lg-strong text-strong">{props.title}</h2>
      <p className="type-body-sm text-subtle wrap-anywhere">{props.state}</p>
      {props.children}
    </section>
  );
}
