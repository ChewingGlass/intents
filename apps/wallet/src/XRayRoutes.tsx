// The routes that the service weighed for a command: the implementation that the intent names, and
// why each other one does not apply.

import type { Candidate } from "@sdp/intents-client/service";
import type { MatchesCall } from "@sdp/intents-command/fill/prepare";
import { implementationName } from "@sdp/intents-command/model/actions";

import { Breakable, Call } from "@/XRayParts";

function verdictOf(candidate: Candidate, chosen: Candidate): string {
  if (candidate.id === chosen.id && candidate.version === chosen.version) return "Chosen";
  if (!candidate.approved) return "The interface does not approve it";

  switch (candidate.status) {
    case "applies":
      return "Also applies";
    case "doesNotApply":
      return candidate.failed?.message ?? candidate.reason ?? "Does not apply";
    case "invalidInputs":
      return candidate.reason ?? "The inputs do not fit it";
    case "unknown":
      return candidate.reason ?? "The service could not tell";
  }
}

export function Routes({ matched }: { matched: MatchesCall }) {
  const call = `POST /v1/interfaces/${matched.interfaceId}/versions/${matched.version}/matches`;

  return (
    <div className="flex min-w-0 flex-col gap-xs">
      <span className="type-body-xs text-subtle">Routes</span>
      <ul className="flex flex-col gap-xs">
        {matched.candidates.map((candidate) => (
          <li key={`${candidate.id}@${candidate.version}`} className="flex flex-col type-body-sm">
            <span className="text-strong">
              {implementationName(candidate.id, matched.interfaceId)}
            </span>
            <span className="text-subtle">{verdictOf(candidate, matched.chosen)}</span>
            <span className="type-mono-xs text-subtle">
              <Breakable text={`${candidate.id}@${candidate.version}`} />
            </span>
          </li>
        ))}
      </ul>
      <Call call={call} request={matched.body} response={matched.candidates} />
    </div>
  );
}
