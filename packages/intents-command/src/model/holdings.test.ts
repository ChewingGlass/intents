import { describe, expect, it } from "vitest";

import { unitsText } from "./holdings";

describe("tokens", () => {
  it("writes base units with every digit that they hold", () => {
    expect(unitsText(1286700000n, 9)).toBe("1.2867");
    expect(unitsText(22297n, 6)).toBe("0.022297");
    expect(unitsText(5n, 0)).toBe("5");
    expect(unitsText(-1000n, 3)).toBe("-1");
  });
});
