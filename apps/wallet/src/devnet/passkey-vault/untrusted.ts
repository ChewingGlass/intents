/// Reads a property of a value that no type vouches for. A missing property gives `undefined`.
export function field(value: unknown, name: string): unknown {
  return typeof value === "object" && value !== null && name in value
    ? Reflect.get(value, name)
    : undefined;
}
