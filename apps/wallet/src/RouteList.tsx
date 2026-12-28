import type { CommandContext } from "@intents/command/context";
import {
  type Fit,
  type RouteOption,
  routeBase,
  routeOptionPlacement,
} from "@intents/command/fill/fit";
import type { Parsed, Placement } from "@intents/command/parse";

import { TOUCH_BUTTON } from "./touch";

type RouteFit = Extract<Fit, { kind: "route" }>;

/// The routes that route selection quoted, and the command without the values that a route writes.
export interface PlacedRoute {
  base: string;
  fit: RouteFit;
}

/// Each route of the list, as the person reads it: who quotes it, what it writes, and its quote.
function optionText(option: RouteOption, fit: RouteFit, parsed: Parsed): string {
  const options = parsed.action?.phrase.options ?? [];
  const words = (key: string) =>
    options.find((entry) => entry.slot.key === key)?.words.join(" ") ?? key;
  const tier = option.tier === 2 ? ", remote build" : "";

  return `${words(fit.bound)} ${option.quote}, ${option.quotedBy}${tier}`;
}

const chosen = (option: RouteOption, fit: RouteFit, parsed: Parsed) =>
  parsed.values[fit.bound] === option.quote &&
  Object.entries(option.values).every(([key, value]) => parsed.values[key] === value);

/// The routes of the command, best first, with the rule that ranked them. A click writes that
/// route's values and its quote into the command.
export function RouteList(props: {
  route: PlacedRoute | null;
  parsed: Parsed;
  context: CommandContext;
  onPlace: (placement: Placement) => void;
}) {
  const { route, parsed } = props;
  if (route === null || route.fit.options.length < 2) return null;
  if (routeBase(parsed, route.fit) !== route.base) return null;

  const { fit } = route;
  return (
    <section className="flex flex-col gap-3xs type-body-xs" aria-label="Routes">
      <p className="text-subtle">{fit.rule ?? "Pick a route."}</p>
      <ul className="flex flex-col gap-3xs">
        {fit.options.map((option) => (
          <li key={JSON.stringify(option.values)}>
            <button
              type="button"
              className={`text-left hover:underline aria-[current=true]:type-body-xs-strong ${TOUCH_BUTTON}`}
              aria-current={chosen(option, fit, parsed)}
              onClick={() => {
                const placement = routeOptionPlacement(parsed, fit, option, props.context);
                if (placement !== null) props.onPlace(placement);
              }}
            >
              {optionText(option, fit, parsed)}
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
