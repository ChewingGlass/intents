/// A line of copy whose `backticked` parts are code names.
export function Ticks({ text }: { text: string }) {
  return text.split("`").map((part, index) =>
    index % 2 === 1 ? (
      <code key={part} className="rounded-xs bg-emphasized px-3xs font-mono text-[0.92em]">
        {part}
      </code>
    ) : (
      part
    )
  );
}
