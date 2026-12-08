export const ALGORITHMS = {
  "ML-DSA-44": { masterKeyLabel: "ML-DSA-44 seed", keySeedLength: 32 },
} as const;

export type Algorithm = keyof typeof ALGORITHMS;
