// A value that the page keeps in `localStorage` under one key. Storage can be blocked, cleared or
// hold another shape, so a read answers `null` and a write or a remove does nothing in those cases.

/// A zod schema fits this type. `parse` throws on a value of another shape.
export interface Decoder<T> {
  parse: (value: unknown) => T;
}

export interface Persisted<T> {
  read: () => T | null;
  write: (value: T) => void;
  remove: () => void;
}

export function persisted<T>(key: string, decoder: Decoder<T>): Persisted<T> {
  return {
    read: () => {
      try {
        const text = localStorage.getItem(key);

        return text === null ? null : decoder.parse(JSON.parse(text));
      } catch {
        return null;
      }
    },
    write: (value) => {
      try {
        localStorage.setItem(key, JSON.stringify(value));
      } catch {
        // The value lasts for this page load only.
      }
    },
    remove: () => {
      try {
        localStorage.removeItem(key);
      } catch {
        // Nothing was kept.
      }
    },
  };
}
