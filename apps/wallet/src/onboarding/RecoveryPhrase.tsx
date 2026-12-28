import { CopyButton } from "@/CopyButton";

/// The words of a recovery phrase in a numbered grid, with a button that copies them. The design
/// system has no such component.
export function RecoveryPhrase({ words }: { words: readonly string[] }) {
  const numbered = words.map((word, index) => ({ position: index + 1, word }));

  return (
    <div className="flex flex-col gap-2xs">
      <div className="flex justify-end">
        <CopyButton text={words.join(" ")} />
      </div>
      <ol
        aria-label="Recovery phrase"
        className="grid grid-cols-2 gap-xs rounded-card border border-default p-md sm:grid-cols-3 lg:grid-cols-4"
      >
        {numbered.map(({ position, word }) => (
          <li
            key={position}
            className="flex items-baseline gap-xs rounded-item bg-emphasized px-sm py-xs"
          >
            <span className="w-6 text-end type-body-xs text-subtle" aria-hidden>
              {position}
            </span>
            <span className="type-mono-sm text-strong">{word}</span>
          </li>
        ))}
      </ol>
    </div>
  );
}
