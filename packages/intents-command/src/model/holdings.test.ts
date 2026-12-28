import { describe, expect, it } from "vitest";

import { balanceText, heldText, numberBalanceText, unitsText } from "./holdings";

describe("tokens", () => {
  it("writes base units with every digit that they hold", () => {
    expect(unitsText(1286700000n, 9)).toBe("1.2867");
    expect(unitsText(22297n, 6)).toBe("0.022297");
    expect(unitsText(5n, 0)).toBe("5");
    expect(unitsText(-1000n, 3)).toBe("-1");
  });
});

describe("balances", () => {
  it("writes a held balance with every digit and a comma in the whole part", () => {
    expect(heldText({ units: "1286700001", decimals: 9 })).toBe("1.286700001");
    expect(heldText({ units: "1234500000", decimals: 3 })).toBe("1,234,500");
    expect(balanceText(-1500000n, 3)).toBe("-1,500");
  });

  it("writes a balance that exists as a number with every digit up to its decimals", () => {
    expect(numberBalanceText(1.286700001, 9)).toBe("1.286700001");
    expect(numberBalanceText(2000, 9)).toBe("2,000");
    expect(numberBalanceText(0.5, 6)).toBe("0.5");
  });
});
