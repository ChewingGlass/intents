import { describe, expect, it } from "vitest";

const sources = import.meta.glob<string>("/src/**/*.{ts,tsx}", {
  query: "?raw",
  import: "default",
  eager: true,
});

describe("scopes", () => {
  it("name no global default scope in any source file", () => {
    const name = ["DEFAULT", "SCOPE"].join("_");
    // biome-ignore lint/security/noSecrets: a public devnet address, split so that this file does not name it.
    const address = ["2KrGvtXAh3zTZrs", "SNKzugM6zjP2WykVLnt7EGBPR4zR"].join("");
    const hits = Object.entries(sources)
      .filter(([path]) => !path.endsWith("no-global-scope.test.ts"))
      .filter(([, text]) => text.includes(name) || text.includes(address))
      .map(([path]) => path);

    expect(hits).toEqual([]);
  });
});
