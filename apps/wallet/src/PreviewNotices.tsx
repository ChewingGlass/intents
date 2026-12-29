import { Link } from "@solana/ui/link";

import { type VersionFacts, versionNotices } from "@/model/version-notices";
import { Warning } from "@/ScopeSettings";

/// The version and builder notices of a preview, each with its link when it has one, then the notes
/// that say what the text changes besides its movements, such as a change of the bunker's scope.
export function PreviewNotices(props: { facts: VersionFacts; notes?: readonly string[] }) {
  const warnings = versionNotices(props.facts).map((notice) => (
    <Warning key={notice.text}>
      {notice.text}
      {notice.link !== null && (
        <>
          {" "}
          <Link href={notice.link.href} target="_blank" rel="noreferrer">
            {notice.link.label}
          </Link>
        </>
      )}
    </Warning>
  ));
  const notes = props.notes ?? [];

  return (
    <>
      {warnings}
      {notes.length > 0 && (
        <ul aria-label="What this changes" className="flex flex-col gap-2xs">
          {notes.map((note) => (
            <li key={note} className="type-body-sm wrap-anywhere">
              {note}
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
