import type { ReactNode } from "react";

/// A part of the primer: a heading, an optional line under it, and its pictures.
export function Section(props: { id: string; title: string; lede?: string; children: ReactNode }) {
  return (
    <section aria-labelledby={props.id} className="flex flex-col gap-2xl">
      <div className="flex max-w-(--container-sm) flex-col gap-xs">
        <h2 id={props.id} className="type-display-sm text-strong">
          {props.title}
        </h2>
        {props.lede !== undefined && <p className="type-body-lg text-subtle">{props.lede}</p>}
      </div>
      {props.children}
    </section>
  );
}
