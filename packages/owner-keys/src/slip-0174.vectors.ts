// biome-ignore-all lint/security/noSecrets: public test vectors of a specification.
/** Every ML-DSA-44 test vector of the SLIP-0174 draft (satoshilabs/slips pull request 2117). */
export interface Slip0174Node {
  readonly path: string;
  readonly fingerprint: string;
  readonly chainCode: string;
  readonly privateKey: string;
  readonly keySeed: string;
  readonly publicKeySha256: string;
}

export interface Slip0174Vector {
  readonly seed: string;
  readonly nodes: readonly Slip0174Node[];
}

export const SLIP_0174_ML_DSA_44_VECTORS: readonly Slip0174Vector[] = [
  {
    seed: "000102030405060708090a0b0c0d0e0f",
    nodes: [
      {
        path: "m",
        fingerprint: "00000000",
        chainCode: "bad2564b2fc5413b569caf520fd8e812490b25467721ba3a6d57d05b66449b9a",
        privateKey: "ac756033129f91856e7e6c5d02a250082b4bc06ca9c1fc0cbd2a4daf4b355c41",
        keySeed: "2edbc9f84d98c576d468f669c2b4cc0258b3974d8d944b5ad20266b824d52a0c",
        publicKeySha256: "35f14c444d69739710d9eb6f219579853b4fe3ed46c46648676cd60280db29b9",
      },
      {
        path: "m/0'",
        fingerprint: "6c6689f6",
        chainCode: "6a9641b62d8a7ecf084a3ae1d906e965ad811e394825b65cb6f7792bee9c0b8a",
        privateKey: "6d00b54eedfac86da354a5573b962bffe5bd03ff5fcf08b1d1fca2f86a515902",
        keySeed: "0df01699a25b5a432e98570ad9fa2d124f1188ae5787cdbfcece45ffb7ecb8cc",
        publicKeySha256: "f80a5eae59ca9eb55f8f61481b01723ae760a866760168ffe1fc2901a439769a",
      },
      {
        path: "m/0'/1'",
        fingerprint: "674ec85b",
        chainCode: "96b4dad1ce9887a70014c031cb0da09be556c887da10c3a26a9ac32aaef51b9f",
        privateKey: "d64f0f29c286773b984229e6b03e4485eea1b16ff4aaa9caedeab673028ca934",
        keySeed: "e2033cc94157be0a21aff40600bf2e30f420900d69bb0f39ee90eac3a6028fcd",
        publicKeySha256: "270c171205795893e26e8330b1acf474bd6d2c2e058193dffcda90a17a3e822a",
      },
      {
        path: "m/0'/1'/2'",
        fingerprint: "95c71714",
        chainCode: "6e89f17df4800aa7d8337487e13e03b3d9bf94502c8f0294d6f51f569d121787",
        privateKey: "873dd58e4fd6dbe62cf9ac035d6f721d441c6b83c9402d9aa0d3e3327e631fa3",
        keySeed: "9f07aa1387375d13addd8748fdfae5b1fb95f156304381966ff0ae00ce627e23",
        publicKeySha256: "61e4d73c9eb230296697d53313781d3fb706977c028bb86d180ed1c89940752d",
      },
    ],
  },
  {
    seed: "fffcf9f6f3f0edeae7e4e1dedbd8d5d2cfccc9c6c3c0bdbab7b4b1aeaba8a5a29f9c999693908d8a8784817e7b7875726f6c696663605d5a5754514e4b484542",
    nodes: [
      {
        path: "m",
        fingerprint: "00000000",
        chainCode: "ecd24de9a9d883e0133e52bdd59dececd1b612c445cf707f9f9370ba85c8533a",
        privateKey: "276a8c4130aba34415d61901a6a68d128a952ed2b16d253d1df23f5aa1105383",
        keySeed: "2e0fb108bf8fd981e8c176e5489eb9d1010714a3ff8094c3aaffe17e5472c4fd",
        publicKeySha256: "aea26ba6f6b530dfdbb387dbbd3d5577bfc010776104459e2b3724a2aafff580",
      },
      {
        path: "m/0'",
        fingerprint: "619386ea",
        chainCode: "f8c8a7bf379a53082a4723af8f59cc058a962ac33a94716ced7cd9f9342c6404",
        privateKey: "16f85a7994d1fd0bceaab76f20e8224f07fad035003447b2a408a67ccc031cf6",
        keySeed: "680646d84341b48a05234b2e9a9cf6a9efaabc595f0ddc48d508436cd07855ae",
        publicKeySha256: "bb4570d57e4012c7760359cbbdc30605a177365d02ce0cdbf729034d5be36202",
      },
      {
        path: "m/0'/2147483647'",
        fingerprint: "b259ea92",
        chainCode: "9948eb227ee6131eb81713fd415bb9456198e50834c0c3ba40f16ff38ae0f6e5",
        privateKey: "17853bce21d6a08cfb889881835a54c2869855decfc97cc754ffda45d4f6a3ca",
        keySeed: "286f17a7f8bb65e8eb4e356d1d500e6b2f927b4fc70159984e518028901f489f",
        publicKeySha256: "6c2aa4c18dc93141f3e76e1d299efa83eb2744f3869b4fa04d3edde0131819e7",
      },
    ],
  },
];
