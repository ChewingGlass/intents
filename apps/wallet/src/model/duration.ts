const UNITS = [
  { seconds: 86_400, name: "day" },
  { seconds: 3_600, name: "hour" },
  { seconds: 60, name: "minute" },
  { seconds: 1, name: "second" },
] as const;

/// "2 days 1 hour" for 176,400 seconds.
export function durationWords(seconds: number): string {
  const words = UNITS.flatMap((unit, at) => {
    const larger = UNITS[at - 1];
    const left = larger === undefined ? seconds : seconds % larger.seconds;
    const count = Math.floor(left / unit.seconds);
    return count === 0 ? [] : [`${count} ${unit.name}${count === 1 ? "" : "s"}`];
  });

  return words.length === 0 ? "0 seconds" : words.join(" ");
}
