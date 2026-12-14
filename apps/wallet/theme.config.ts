import type { ThemeConfig } from "@solana/ui-theme";

// Intents wallet: vault green marks the one thing to do, the greys lean slightly toward it, and the signed
// text is set in Plex Mono so it reads like a document.
const theme = {
  name: "Intents wallet",
  configVersion: 1,
  modes: { available: ["light", "dark"], default: "system" },

  color: {
    neutral: { tint: 0.08 },
    brand: { color: "#0E7C66" },
    primary: "brand",
  },

  fonts: {
    text: "geist",
    display: "text",
    mono: "ibm-plex-mono",
  },

  icons: { style: "line" },
  menu: { style: "inset" },
  radius: "round",
  motion: "balanced",
} satisfies ThemeConfig;

export default theme;
