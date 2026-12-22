# Text verifiers on Vector

Status: Phases 0 to 7 are done, and the internal review of phase 8 is done. Both text verifiers,
registry scopes and the guard pass in LiteSVM. The Squads suite passes with a Vector member,
guarded and unguarded. The surfnet e2e `e2e/vector.mjs` passes. On devnet, after the Token-2022
guard upgrade, a Vector wallet sends SOL with an external fee payer, through Kora and from a
guarded scope. An ML-DSA-44 wallet also sends SOL. The Bunker program, its definitions, routes
and scripts are deleted, and the devnet Bunker program is closed. The wallet app runs on Vector
accounts. The wallet edits its scope through the `chewing.glass/scope.*` definitions.
External audit sign-off remains pending.

Class: Critical (SDLC §2). The change moves authorization and fund movement to new programs.
Internal security review and external audit sign-off remain pending.

## Vector revision and devnet

The verifiers use Vector commit
[`4a6177ecf1fe335c7172674c7c448b2b55312e51`](https://github.com/blueshift-gg/vector/commit/4a6177ecf1fe335c7172674c7c448b2b55312e51).
The LiteSVM tests load the executable that this commit includes. The fixture manifest pins its
SHA-256.

Blueshift's published address was absent from devnet. The devnet build changes the
`declare_id!` in `sdk/rust/src/lib.rs` to
[`AoigpuRz2TBSP2jPUPTWvxsdY9i5DMqM1GhB3vyrSWPU`](https://explorer.solana.com/address/AoigpuRz2TBSP2jPUPTWvxsdY9i5DMqM1GhB3vyrSWPU?cluster=devnet).
Agave 4.3.2 builds it with SBPF v3 and the upstream lockfile. The finalized executable matches
the local build at slot 532715777. Its SHA-256 is
`a3d782c0e8fd70b628510e9fa3100c96f43d5aabb6c1de05d9bb2e0f1101e8e8`.
The development upgrade authority retains control of this instance.

The development upgrade authority `devnvWJS2kS48VAT4HwMmwUpHHYxRpp7R7r9DMUMMkE` also controls these
devnet programs. Each verifier and the guard are `--features devnet` builds.

| Program | Address | Program hash prefix |
| :-- | :-- | :-- |
| `text_ed25519` | `3ugByV8AwyDqogygjeoizisxANiNqexbnws2zBzSjjUM` | `b6adfcaa3d1be798` |
| `text_mldsa44` | `AQyBAuaRS9XeuedCB4Eqj7ZJVij3sM58RFwow5boKUTa` | `efa244d42b7efbcb` |
| `scope_guard` | `3tjNFiqSj6MxhKw7vPn8hxkj6z5y4R2VvrfTNpMi42Tm` | `8b23e26bfa934ddd` |
| Registry | `RegiWVaiNg2hMJQ6HLysgBx8BkYoxJ27apKVw2Kujky` | `aef0790ad54be838` |

The registry was wiped and initialized again on 14 December 2026, with every definition published
again. `devnet/definitions.mjs` names the devnet Vector core in place of Blueshift's address, so
the Vector account definitions run on devnet. The pause accounts of both verifiers exist, and the
upgrade authority holds them. The first devnet run of `e2e/vector.mjs` landed these transactions:

| Step | Signature |
| :-- | :-- |
| Create an open wallet | `4YHDNKGnoUNGshNGo224Km5rsLnuEJWD7Ws12JvNm1WZQPJb8FMrLcinq7xMWH4bSUVjFC91o6sYbTt9RihVCxxP` |
| Send with an external fee payer | `2Zsr1cgtK4TLHNuRiqj7FMxRjuCAWEC3ADfqG4fXh8ZVuBv8vMEsvTGVoB8dmry6r7Kz9cGyYEr34nACKj8WNSCL` |
| Send through Kora | `4wCAKgWeLP38Ep6ypG7SJmoAETLzcGRQ89SGXvBBXJ8YuURGu2S6DHueT8ytyr8KWzFXCspWESh8x2FbNhatDtCp` |
| Send from a guarded scope | `3vzqnGeApXDSAdFUzkrSTJrKZuvSz2fK1qJxf9BymU4MLLtXmTgW8h1T9Wz5taKLmwVyTjWGUBbmoe7jYrrYsWHp` |

The prefix is the `solana-verify get-program-hash` of the deployed program. Each one equals the hash
of the local `--features devnet` build. The Token-2022 guard upgrade landed in
`2EXquB5nG7dX6W1pRHJsfpCZK56LJ2EN5mfUVYDDsScnYFq51w92V22VbGzHseeREgR8hp2M5YpCGCMgcQohh2U8`.
After the upgrade, `e2e/vector.mjs` ran again on devnet with a local service and a new Kora:

| Step | Signature |
| :-- | :-- |
| Create an open wallet | `5x5MHeBtCNhtZTuKpbrm2GwgfKzBpv96jdBTvgi4q9S1EB85gcCV9NuYjBbTuLj8pZgREPKVUkjW8p5q8dk8X9Qq` |
| Send with an external fee payer | `5VQ2TkdXka5qUocbWVuGeWJiN8R61cw7un8KY4J2uozUiKoyrCvMo3zRFfHyZvcpdbwQNDrKwfENC1WCuYseaw5N` |
| Send through Kora | `5BQUEr7stdKVnSiPkeYamLwd2NfTs523taM2UAjaphqoQdr3siVbtFwhcdnv3dDdX3UDqikU4BqroSg1Mu1JvBFY` |
| Set up a scoped wallet, last step | `4SguogZr68ygZfFnAgCdRrwBW7YmYr9EgvQBS5hjdzSA7YaLmfXa2xtnjfqkmFtkb7XKnivRBf718khtNERN52Ah` |
| Send from a guarded scope | `3uFVVjmWmP9bCSfsgAb8KXXkgApupYdsbqffCJArSU6rqrTaGp8uCycyM6EWNHM8bdC6wcD8huDBob9sW1DfYRZv` |
| Create an ML-DSA-44 wallet, key write | `5vzfqaqUtVJJ83F7etn73pDkdTUYiwgS9mfBQfxg66PSs9tqhoF5xCgkjaS8ciCA6Njh9nMnvBXoyHM2en4Z8FBG` |
| Create an ML-DSA-44 wallet, last expansion | `2ejrF9TpYiu8tqcufjPjwuiXngxNEEpwLj1eRVC7kEVdKQJNcmx4TMnZcrT1L4UXJiF8uk4QmLj46xi5VS25vuFZ` |
| Fill the ML-DSA-44 signature buffer | `67nmGudpLNB37JJtbMrRyQr9YMS332wT3uYwaXvpiH1VZjoyfx31ZnkgeDtaj82XUhSnaB96DDzt8AZZY7mVTMz2` |
| Send from the ML-DSA-44 wallet | `2DhzxsTJ1D38zLYdWGBGHjgXq2JJ59nLnPJKNqGBsD9Vf5JaRA2U2ELSkg1YqaqnSQZsYGiBvXDLoPfp7BEYNfXE` |
| Close the ML-DSA-44 signature buffer | `3N1ByL1N42JtSwFZyp2a9V8aV8wHZr9PbuWBiSx4brNdgyM1CZJEjzY2Fn4V5xXn1Ew8KowxrhSBkckftkEfuDsi` |

On 14 December 2026 the registry, the guard and both verifiers were upgraded again from local
`--features devnet` builds, which are not verified builds, and the scope definitions were published.
`e2e/vector.mjs` then ran on devnet with a local service and Kora:

| Step | Signature |
| :-- | :-- |
| Upgrade the registry | `5r4ViVaasJzLCyQsdc5yxbsyBTAhB5hTBJCUT7tBup3atDBGnVJeZNK4QcajbPpS2A8xv7jwVFkgAd5SUtjdJS5n` |
| Upgrade the guard | `2wsPJPAwFGrd2F4idMeGPmejC6SSJsN5XtZJj3skneqYME18sr2RinErMPQGoauEGL1YkGTULsGVqU8JiMWDKZiE` |
| Upgrade `text_ed25519` | `5yKi57cBSWwU8RKsJ5UTBUdBKpUg4x1aXnBGkxdPYQXP1WiVtNSQmGVz11goKFH3Ed6ZPQFtke75pwionvyumM71` |
| Upgrade `text_mldsa44` | `48DNbpQdPcfvjDxkds8DiZGx6m6NEFVYtzVhd2tG4Mc8tDwV75Czn2s153XveaqzjthaxU34CFBh3X1TJ2VxsRU3` |
| Send through Kora | `2bhH1C2WyJm8NSvz9LPbC8Q4XD1YjkSqqaTLd8xpL4N9gc9Q1JPh5BYTgXPXHQwKv2qjTZxzHojkFx74HLmZhhuc` |
| Cancel every unsent text | `3ytnsDT5FyfbzbDhRUmhwuMToCHt2Bpnbrp5wDcngFDQ8ewyAKhqsemqj6D8wCGvWubUjW1ZjTmR6W17EnopJ9fv` |
| Send from a guarded scope | `4Y3WmbaKCQKWz6YmFhACnQVV2RouCZefRRmpLdQtpZkvhf9enfxBy5z4ToY6pWC6q41craXzPokbXZyHFYVxBxTp` |
| Change the scope (`scope.setMaxMessageAge`) | `54DQCyj5UDMqoq984TAqBNjNRLaucfTz5eMVm1MZSaUzNJAfTW1LWKuMRhuMVR7NXm146sV6d7tUHtpSaKDCCrn4` |
| Send from the ML-DSA-44 wallet | `2CaXbbar3QvHJPpruwGBXuc5hkyNncj9efs9Ftu1tXcWpcGgF93eHEftaxE1w1MmLGHjj7Pzj11CVQVhYTTDkafL` |
| Cancel the ML-DSA-44 wallet's texts | `5FDoV94n2RztCWMt42aYixv2kKsJBVAeBWJf5jHMKcpscA844uymfoJrqNVkmwihjATrbGscfeK8d9qTGcw6RwQn` |

Ship (`scripts/ship.mjs`) then deployed twice on 14 December 2026, from local `--features devnet`
builds. The first ship came from commit `71f122a3`. The second ship came from commit `889de22c`.
The second ship moved rent to the system wallet. It also created the devnet default scope.

| Ship | Step | Signature |
| :-- | :-- | :-- |
| `71f122a3` | Upgrade the registry | `4BaUu9xPgRHfN8kP1YcRCjZhJph3uB7vKdDSxSM13Fd3zHhKYb2pRsPyZBYDGHnNVod6cUKDngoerDUjhvnz3JLG` |
| `71f122a3` | Upgrade `text_ed25519` | `53VNHAmdnLaWUzHzMoSqk8Htd3UVv5VvYHEz3VqMhxzcW9nbwN7YYJQLNydnrdZtEwpkXUVXn6hZspXPoB15RsaE` |
| `71f122a3` | Upgrade `text_mldsa44` | `3721K4hZePNtr4SmEbgxwnqPjCkEPKQFmHq2ALAgooJndCqp7xXD5qea9thF8MiQX3hvP23rbfG2V14WhNUSopoU` |
| `889de22c` | Upgrade the registry | `2URCEPnThzTM4oThZhxxn4TXqi2LhMHwUL2ajQPW73HP65oJh7dFeGgiZXaLm2rgvbkjFeoJo2wEyLWSinrvp9JB` |
| `889de22c` | Upgrade `text_ed25519` | `KnRhczghsm6AmDwkeFvQjvnCzSqpdhtj8zsHpaFUkZ15epmkmVPYNuEwmisTH6yB8UuGkXoeiDc8Q5UadYrCrip` |
| `889de22c` | Upgrade `text_mldsa44` | `g6paYopQE7tojkSjCcqP4HJkrYt2qiSS9rJ5Z13kgx28fv7Qp11V6GMhksrVrLycT3XLRWquvWVBnJrSCs7D4g9` |
| `889de22c` | Create the default scope | `5gXcTpsWvth5gxke92S54sKXU8TGosj11vBwhf7ypEUHhEUNXD4v5ufcSLZAGVRG1XCxh7pJLfNJXiYNKXJ7RHGY` |

After the second ship, `e2e/vector.mjs` ran on devnet against the hosted service:

| Step | Signature |
| :-- | :-- |
| Label through Kora, with rent from the system wallet | `MRmKqS8f57NDZJxBaZzqZwpbh81rTEYTUTqKvdVcAnCrhK6paC7JppgvhQW4a3iNrkPoC2ZjBi2qMr36ABnqr4n` |
| Create the wallet's own scope | `4Ubu2yYazY4qzJ9BoAwkwNvY9fhF2nWUeuagv6Xt6dtdawaGbhDRnKktWdVj3Nduum1nH9HmZY6KJbyqMHdyCX1J` |
| Move the wallet to its own scope (`Migrate`) | `255CpxPfatEeoWVY8CF1oj2uZMvKhG8Uud8eWKBGbPYXHiu7ifGnupAwtRdMhnbBv2oYCsYPaWKRzLjtGjJKjZn1` |
| Send under the new scope | `3iV5Hax4dpbjkNy75QGPbwQp4hg58h6KPsAuzm8aZbs3emkqgCEiuHt5oVhgs2k7UHXBEE5pdJun7dKvMHbnYsPU` |

The third ship came from commit `45642a21`. It gave each wallet its own scope and wrote the devnet
scope defaults to `EqjhNouKKtdjSgTJnitKz3rZRG74e6rcKtwjBDoBUAMY`. A wallet from an earlier ship has
a 34-byte identity tail, which the verifiers no longer parse.

| Step | Program hash prefix | Signature |
| :-- | :-- | :-- |
| Upgrade the registry | `876595060dfd543a` | `5ZgdmrZtctZ3pWXQjBsMz3DWv4YzQrNV6kKB65qXctxXnwKKcZSmWYTJxdj43NxWVYEsKfW5E9yQyHjYKCSdHiEv` |
| Upgrade `text_ed25519` | `1ce51c8a6163c820` | `4KNyjY4fxyT2A7imuatamUfy5SJrxnw9tDTxLt19ntWezsh2gYisewBqjR84XWDRBSp5qozEtaN7sxKNhj2x5K2P` |
| Upgrade `text_mldsa44` | `d2c065d2fab2df4c` | `2gmTXSok16xB3rxJps8ij5KEowhJxidewSeez2hhEsdY4YwfXrMdiGtQVk4AJt8y292z8Q6saVGbqXZ7KgDp39o1` |
| Upgrade `scope_guard` | `4efdc6fa3dae6ce5` | `3AcD9JR4XTZeLLKNiTzFiS2SoctGTT2pLeyoq8m2oyM2EgC1y3DrmyvkzdrJJ93rGHy4MZfdycRs2hBjdvQqr5Ex` |
| Write the scope defaults | | `4jBdtnnD7KpQNwzPos3mTS3CNAvzqMLkpzVnrhUAaZwGd8wpVga7KhTjHx69JoHjU9F1AbRdyF2rzoeBgHFq5Hq4` |

After the third ship, `e2e/vector.mjs` ran on devnet against the hosted service:

| Step | Signature |
| :-- | :-- |
| Create a wallet and its own scope | `4CGixS1qMfS7R5xBxSzx5CiXVQ19c7okaUgmtkxCfwDZwRiZFuxxz681rYVYptctNRrNdusmmry9qY3yi5doK7ir` |
| Widen the own scope, with no `Migrate` | `5VfeGaAZPEfTSNEVn8w5udXy7WkpkgrAagTpSHi2x8mg3xwuns9jkWGiwo5Mn5QH3B362Qz9gNajncwt3wrqhesZ` |
| Send under the widened scope | `2HmTTW6CCkdRbHovCfsMNWQsCDq3wVorH7B3zWrvT4PsXgMwN1vNEPhSHdYVv5Nhjfus8jZCQwcGfY4gdgQLB3gF` |
| Create a wallet for custom entries | `3Ls3rvqhQGKFtTKPeYRsWRXX3RRmjpfqMXvkYfVurPBLLB5ctAGu3hiiGj3aYQkEAa5rbM296CP2Kvgz5VmazDSo` |
| Add and remove entries in one text | `5qUKQBH2AzmqtxkTn2DuTB4mBoCzMbaAaawFdk9Z4JpaDubYh8H34wEqyVrWeeMCsZ7D18iqCjf2u8z22GYeDVw7` |
| Send under the custom entries | `4G8DwoV7JZB6hUhe6iNdJQA7snwNbuT1yTK8Yh4gDva84j9a3Jfz7n4Lrxt4bXd7rVobU52WnAf6iMzB4VM9KZYm` |
| Create a wallet in a shared scope | `ukpee8ZoJnbSd1PRqFEHEs4KtVfTjRkSDcJSMeHGQ5nTcJrCAkGBt7dEyRVj4m9ogUdsVewemYwXrcH2EnyMtV6` |

The program hashes in the first table are from the earlier verified builds. The third ship table
holds the current hashes.

The guard counter grew to 8,152 bytes after that run. A counter of the old size does not load, so
a guarded devnet wallet from that run registers a new counter.

The ML-DSA-44 verifier uses the same
[`solana-ml-dsa` revision](https://github.com/blueshift-gg/solana-ml-dsa/commit/5a9aec2807e35b76722894cb6c93c11a219c6d3a)
as Blueshift's verifier. It expands one polynomial per CPI so registration fits the compute budget.
The first expansion writes two zero bytes. This aligns the prepared key without changing the
identity or adding bytes to a send.

## Measurements

All runs use the same test keys and legacy compute-budget prefix in LiteSVM. Sizes use signed v1
transactions, which put the budget in the header.

| Path | Baseline CU | After wire and encoder changes CU | Before signer rule CU | Previous CU | Current CU | Baseline bytes | Previous bytes | Current bytes |
| :-- | --: | --: | --: | --: | --: | --: | --: | --: |
| Vector Ed25519 SOL transfer | 158,037 | 104,140 | 91,791 | 94,063 | 94,220 | 1,183 | 917 | 917 |
| Vector Ed25519 USDC transfer | 185,024 | 132,141 | 129,928 | 133,088 | 133,257 | 1,352 | 1,098 | 1,098 |
| Vector ML-DSA-44 SOL transfer | 417,217 | 363,286 | 348,079 | 350,242 | 350,376 | 1,152 | 886 | 886 |
| Bunker SOL transfer, open scope | 121,799 | 90,664 | 90,664 | 90,676 | 90,823 | 836 | 836 | 836 |
| Bunker SOL transfer, 10 scope entries | 123,577 | 92,498 | 92,498 | 92,510 | 92,657 | 836 | 836 | 836 |
| Bunker SOL transfer, 500 scope entries | 123,778 | 92,741 | 92,741 | 92,753 | 92,900 | 836 | 836 | 836 |

Ed25519 SOL `Verify` data fell from 430 to 164 bytes with the compact invocation. The relay payment
leaves it at 164 bytes. The USDC transfer includes the system PDA as a separate authority account.

| Fee-paying SOL send | CU | Transaction bytes | Signed text bytes on localnet |
| :-- | --: | --: | --: |
| Bunker, open scope baseline | 103,486 | 878 | 345 |
| Bunker, open scope before registry scopes | 103,490 | 878 | 345 |
| Bunker, open scope rerun | 103,637 | 878 | 345 |
| Previous Vector flow, main nonce | 211,422 | 1,149 | 294 |
| Previous Vector flow, nonce account | 220,922 | 1,182 | 294 |
| Previous Vector checkpoint, main nonce | 109,470 | 951 | 334 |
| Previous Vector checkpoint, nonce account | 112,929 | 984 | 334 |
| Vector relay payment before scopes, main nonce | 108,506 | 935 | 334 |
| Vector relay payment before scopes, nonce account | 111,965 | 968 | 334 |
| Vector relay payment, main nonce | 109,215 | 935 | 334 |
| Vector relay payment, nonce account | 112,674 | 968 | 334 |

A relayed flow of two SOL sends uses 245,431 CU, under the relay's limit of 1,400,000.
An ML-DSA-44 co-signed account creation in LiteSVM uses 361,392 CU and 3,439 bytes with the signature
inline, and 361,316 CU and 1,052 bytes with the signature buffer.
The unpaid Vector SOL transfer with a nonce account uses 97,679 CU and 950 transaction bytes.
The guarded Vector Ed25519 USDC transfer uses 151,453 CU and 1,238 v1 transaction bytes.
The guarded USDC transfer crosses the 1,232-byte packet limit when it encodes every address
inline. Its LiteSVM test succeeds. Network submission needs an address lookup table or fewer bytes.

The text comparison uses `localnet` for both paths. The Bunker benchmark executes with
`Network: Mainnet` and signs 344 bytes.

The Squads and Kamino measurements below use their existing paths. The two member rows come from
the ignored test `measure_vector_member_execute` and, before Bunker retirement,
`measure_bunker_member_execute`. The Bunker rows in this file are history. The CU of
the Vector member varies with the random test keys. Its `Verify` data is 373 bytes.

| Path | Bytes | CU | Accounts in largest call |
| :-- | --: | --: | --: |
| Existing Squads execute of a stored transfer | 1,588 | 219,735 | 16 |
| Existing Squads execute with a lookup table | 1,625 | 226,838 | 18 |
| Squads execute of a stored transfer, Vector member | 1,509 | 282,000 to 287,000 | Not measured |
| Squads execute of a stored transfer, Bunker member | 1,440 | about 278,000 | Not measured |
| Existing Kamino deposit | 986 | 161,189 | 21 |
| Existing Kamino withdrawal, one leg | 1,182 | 191,461 | 33 |
| Existing Kamino withdrawal, two legs | 1,363 | 404,943 | 33 |

The rent payer is the wallet's system wallet, up to the rent cap that the owner signs. The relayer
never pays rent. The fee payer is external, and neither the Vector account nor the system wallet can be it.
The registry restricts the rent payer to approved funder slots and checks its rent allowance. Every wallet uses the maximum stored in its scope.
The scope defaults store five minutes.

## Goal

The owner of a wallet signs intent text, and a browser wallet shows the text as it signs. Vector
(`github.com/blueshift-gg/vector`) holds the account, its nonces, its key changes
and its signing as the account. A text verifier for each signature scheme checks the owner's
signature over the text that the registry renders. The bunker program retires.

## Compatibility

Nothing that exists is kept. Bunkers, their vaults and their funds on devnet are dropped, not
migrated. The bunker program, its accounts, its definitions (`definitions/bunker`) and its service
routes are deleted. A registry instruction, account or wire struct changes in place: no `V2` type,
no second instruction beside the old one, no reader for the old layout. Where a layout changes,
devnet redeploys the registry and republishes the definitions from scratch.

A plain Vector account must move assets held under its Vector address with a plain Vector
transaction before it switches verifiers. The text verifier has no migration path for those
assets. It uses the system PDA as the vault.

## Components

| Component | Owner | Does |
| :-- | :-- | :-- |
| Vector | Blueshift | Vector accounts, nonces and nonce accounts, `Migrate`, `Passthrough` |
| registry | existing | Checks a span against its intent and renders the text (`begin_inner_intent`). Checks the guards (`end_intent`). Holds scopes and checks an intent against the scope that its caller passes. |
| `crates/core/vector-text` | new | The parsing and the text that both verifiers share. It reads bytes and calls no program. |
| `programs/core/text-ed25519`, `programs/core/text-mldsa44` | new | Anchor v2 programs: the accounts, the registry call, the pause and one scheme's signature check |
| `crates/core/owner-schemes` | existing | Signature checks over text in parts |

The registry holds no Vector-specific code.

## Identity

A text verifier's identity is `key || scope || index`. The scope is a tagged enum of 33 bytes.
Tag 0 is `Own`, followed by 32 zero bytes. Tag 1 is `Shared(address)`, followed by a nonzero registry
scope address. The index is a little-endian `u16`, so the tail after the key is 35 bytes. No scope is
open and no scope is a default. The parser refuses another tag, an `Own` with nonzero bytes and a
`Shared` with the zero address. A key can open separate wallets at distinct indexes within the same scope. The first identity and verifier fix the
Vector address. `Migrate` can replace the identity and keep that address. The current scope
must permit the migration.

The verifier parses the index as part of the identity. Ordinary signed text omits the index
because the nonce fixes the account. The migration intent prints the destination identity's
index along with the new key, scope, and verifier.

The system PDA derives from the Vector address and serves as the vault. The vault owns the label
book and the holdings that the guard checks. Scope checks use the vault address even when a
Vector administration span signs as the Vector account.

## Transaction

```text
[compute budget] [verifier.Verify] [vector.Advance]
[vector.Passthrough: span, registry.end_intent, optional System transfer]
[verifier.BeginFlowStep] [vector.Passthrough: span, registry.end_intent] ...
```

The first `Passthrough` always invokes the registry's ordinary `end_intent` immediately after the
checked span. It evaluates the assertions and returns the scratch account's rent to the payer.
A fee-paying span then invokes one System transfer. A flow pays the fee once, in the `Passthrough` of
its last step. The registry reads only the checked span. Each later flow step adds a `BeginFlowStep` and a `Passthrough`. Each step closes its scratch
account before the next step reuses it. A failure rolls back the transaction and its nonce advance.
Vector caps each Passthrough call at 64 accounts. The planner caps the whole transaction at
64 distinct accounts.

`Verify` comes immediately before `Advance`. Vector hashes the transaction and the current nonce
into its next nonce. The verifier checks the signature over the rendered text for that nonce.
`Advance` sets `valid_until` to `u64::MAX`. The registry enforces the text's UTC window.

A cancel is `[compute budget] [verifier.Verify] [vector.Advance]`, with no registry call. Its
`Advance` moves the main nonce or one lane's nonce account. A relayed cancel adds one `Passthrough`
that holds only the System transfer of the relay fee from the system PDA to the fee payer.

Each `Passthrough` has one signing address. A span of ordinary intent instructions uses the
system PDA. A span of `Migrate`, `Withdraw`, `Close`, or `CloseNonce` calls uses the Vector
address. Mixed spans fail. All steps of one atomic flow use the same signing mode.

## Verify

`Verify` starts with `0`, then `issued_at` as a little-endian `u64`, the envelope length as a
little-endian `u16`, the envelope, and the compact invocation. Ed25519 appends its 64-byte
signature. ML-DSA-44 appends its 2,420-byte signature when the transaction fits in 4,096 bytes.
Otherwise it places a signature buffer after the nonce account slot. The verifier reads a buffer only
when the account in that slot is one: the verifier owns it, and it holds 2,420 bytes. Either
location holds a signature of the identity's key over the same text.

The first invocation in a flow has prefix `0xff`, the step count, and the first check's account
count. The counts are `u8`. Each later `BeginFlowStep` holds its own compact invocation.
The staged instruction starts with `0x88`, followed by `issued_at`, the step's SHA-256 text hash,
and the invocation.

The compact invocation uses account references and reads both document IDs from registry
version accounts. The verifier takes program IDs, accounts, and data from `Passthrough` and the
instructions sysvar. One declared writable bit per inner account occurrence preserves the
recipe's roles. The layout's built count and writable bitmap describe only the primary calls.
The registry checks those roles and guards the effective writable accounts.

The Vector `Passthrough` call count includes the primary calls and `end_intent`, plus one when a
fee is present. For each call, Vector encodes its account count, its little-endian `u16` data
length, and its data. Each call's accounts start with the callee program, followed by its
account metas. `end_intent` uses its existing eight-byte discriminator and takes the payer,
the scratch account, and the guarded accounts other than the payer. The optional fee is an
ordinary System transfer with its amount in little-endian lamports. `Verify` carries no
additional fee or finalizer bytes.

The fixed verifier accounts are the Vector account, the message address, the instructions
sysvar, and the nonce account. The main nonce uses the Vector account in the nonce slot. An
ML-DSA-44 signature buffer, if any, follows that slot. The verifier pause account and the registry
program come next.
Every intent adds its scope next, before the registry check accounts. A later
`BeginFlowStep` takes the same scope after its nonce slot. Opcodes `0x85` through `0x87` manage the signature buffer.

1. Refuse a `next_key`. Refuse an intent while the verifier is paused.
2. Require one `Advance` immediately after `Verify`. It lists the Vector account and its optional
   nonce account. Require the exact sequence of declared steps. Refuse any additional
   `Passthrough` that names the wallet.
3. Derive the signing address from the callees. Refuse two signing modes, a mode mismatch,
   or a mix of Vector and other calls. Vector administration requires an approved static recipe
   that fixes the Vector program address for each call.
4. Rebuild each span and require its `end_intent` as the next call in the same `Passthrough`.
   Check its writable payer, scratch, and guarded accounts. Use the system PDA for the label book.
   Read the scope from the verified Vector account and require that exact registry account.
   For `Own`, derive `["scope", system wallet]`. The verifier refuses the span when that account does not exist.
   Pass the scope address in the signed text policy, with its account after the output intent accounts.
5. Call `begin_inner_intent` for the first step. Preview each later step through the registry
   without writing a scratch account. Check each preview against its staged text hash.
6. Verify the owner's signature over the complete ordered text, network, and nonce.
7. At each later `BeginFlowStep`, start the normal registry check and compare its rendered text
   to the same hash. This binds the text evaluated against the current state to the signed
   preview. The previous step closes the scratch account before this step writes it.
8. Require the main nonce for a span that writes the system PDA's own label book. A main nonce
   advance invalidates outstanding lane signatures.

A cancel has an empty compact invocation and an `issued_at` of zero. Its accounts are the Vector
account, the message address, the instructions sysvar and the nonce account. An ML-DSA-44
signature buffer, if any, follows the nonce slot. An unpaid cancel takes no pause account, registry
program or scope. The verifier requires `Advance` immediately after `Verify`. It refuses any other
`Advance` and any `Passthrough` that names the wallet, with `CancelNotAlone`. It then checks the
owner's signature over the cancel text. A failed check is `CancelSignature`. A nonzero `issued_at`
or an extra account is `CancelArguments`.

A relayed cancel puts a `Passthrough` of the wallet immediately after `Advance`. It signs as the
system PDA and makes one call: a System transfer from the system PDA to a writable signer of the
transaction. Any other call is `CancelNotAlone`. The pause account and the scope follow the
signature inputs. The verifier refuses the cancel while paused, and refuses a scope that is shared,
not `editable`, or guarded with `CancelRelayScope`. The `Relay:` line of the cancel text names the
transfer's amount and recipient.

The invocation's built count fixes the boundary inside each `Passthrough`.
The verifier requires `end_intent` at that boundary. One SOL transfer may follow it, in a single
span or in the last step of a flow. `Verify` fixes the step count and refuses a fee on any other
step. The last `BeginFlowStep` also refuses a fee while another `BeginFlowStep` follows it.
The flow text has one `Relay:` line, at the place that a single span puts it.
The transfer debits the system PDA and credits the checked signing payer. The verifier
derives the signed fee from that exact transfer. A missing end, a second transfer, or a
payment with a different source, destination, amount, or position fails.

## Text

| Line | Rendered by |
| :-- | :-- |
| The intent or the ordered flow steps | Registry checks and the shared renderer |
| `Rent:` | Registry, `Rent: up to <amount> SOL from <payer>`, before `Valid:` and `Relay:`. The payer is the system wallet's label from its own book, or its address. The line is absent when the rent cap is 0. |
| `Relay:` | Verifier, in Bunker format `Relay: <amount> SOL to <address>`. Present only for the transfer after `end_intent`. |
| `Valid:` | Registry, from issuance and expiry. All steps of an atomic flow share one window. |
| `Network:` | `vector-text`, from the build's cluster |
| `Nonce:` | `vector-text`, one Base58 value for the main nonce or effective lane nonce |

The first main nonce hashes the Vector seed and latest slot hash. The seed fixes the Vector
address. Each later nonce hashes a transaction whose `Advance` lists that address. Vector can
store the same next nonce for multiple signers in one `Advance`. This verifier requires exactly
one Vector account in `Advance`. Migration resets the main nonce using a fresh slot hash before
the new verifier can sign. These checks let the nonce identify the wallet without an
`Account:` line, assuming SHA-256 collision resistance.
([Initialize](https://github.com/blueshift-gg/vector/blob/4a6177ecf1fe335c7172674c7c448b2b55312e51/programs/vector/src/instructions/initialize.rs),
[nonce initialization](https://github.com/blueshift-gg/vector/blob/4a6177ecf1fe335c7172674c7c448b2b55312e51/programs/vector/src/instructions/mod.rs),
[Advance](https://github.com/blueshift-gg/vector/blob/4a6177ecf1fe335c7172674c7c448b2b55312e51/programs/vector/src/instructions/advance.rs),
[Migrate](https://github.com/blueshift-gg/vector/blob/4a6177ecf1fe335c7172674c7c448b2b55312e51/programs/vector/src/instructions/migrate.rs))

A lane's first nonce hashes its account address and the latest slot hash with a domain tag.
`Advance` checks that the lane belongs to this Vector account and includes the lane in the
transaction hash. The text uses `SHA-256(lane nonce || main nonce)`. A different lane or an
advance of the main nonce invalidates the signed text.
([InitializeNonce](https://github.com/blueshift-gg/vector/blob/4a6177ecf1fe335c7172674c7c448b2b55312e51/programs/vector/src/instructions/initialize_nonce.rs),
[Advance](https://github.com/blueshift-gg/vector/blob/4a6177ecf1fe335c7172674c7c448b2b55312e51/programs/vector/src/instructions/advance.rs))

A cancel text is one line, then `Network:` and `Nonce:`. The line is `cancel every unsent text`,
or `cancel every unsent text in lane <nonce account>`. A relayed cancel puts the Bunker
`Relay: <amount> SOL to <address>` line before `Network:`, as an intent does. The nonce is the main nonce or the
effective lane nonce. A cancel text has no `Valid:` line, and every intent text has one, so no
intent text equals a cancel text. An intent text on a cancel fails, and a cancel text on an intent
fails. A cancel of the main nonce changes every lane's effective nonce, so it stops every unsent
text. A cancel of a lane stops only that lane's texts. After a cancel lands, its own text names an
old nonce, so the cancel cannot run again.

The span fixes the signing address, so the nonce has no mode marker. An invalid mode causes
verification to fail even when the owner signature matches the text.

Flows group adjacent steps with the same exact implementation ID. An implementation change
prints the new ID. Each step retains its own outcome and any checks it states. An atomic flow
can omit the source from a transfer that names the effective signer by address. The compact
line has distinct framing. Its first ` to ` fixes where to restore the signer address from the
wallet that the nonce binds. Other transfer sources stay visible.

A paid message places `Relay:` before `Network:`, `Nonce:`, and `Valid:`, in Bunker's
suffix order. The client sets the transaction fee payer to the same checked signing account that
receives the payment. The onchain verifier checks that account and the owner's signature over its
address. The Instructions sysvar exposes instruction accounts and omits the message fee-payer
field. [Instruction introspection](https://solana.com/developers/docs/core/instructions/instruction-introspection)

Each later step of an atomic flow has a preview that fits in the 1,024-byte Solana return-data
buffer.

### SOL send and relay fee examples

| Case | Bunker signed text | Vector signed text |
| :-- | --: | --: |
| Main nonce, no fee | 280 B | 269 B |
| Main nonce, fee | 345 B | 334 B |
| Lane, no fee | 280 B | 269 B |
| Lane, fee | 345 B | 334 B |

Bunker uses lane 0 for the main nonce comparison and lane 1 for the lane comparison. The examples
below pay a 0.001 SOL relay fee to the same payer.

**Bunker**

```text
chewing.glass/system.token.transfer@1.0.3

transfer 1 SOL from DRbtUFFafLhjsBYDWrmt8QVbpSMsMPgZfQCWiGUWRanV to A83uKesNqG6aqDmWtL33HBByxSQAvaghS5yasK3sryYS

Relay: 0.001 SOL to 25dqU2BT7tC3xVFTC6P69phkMyuJoYXSsFT26xuYnexA
Vault: 0
Network: localnet
Nonce: 1-7TufqLr53vRE2o7AV83wUbRTTPuvTzHDT8X3y51PBgV2
Valid: until 04:28:40 UTC
```

**Vector**

```text
chewing.glass/system.token.transfer@1.0.3

transfer 1 SOL from 4UaXVWLJcevmCuRWJNL7w9LEKmPZPWpmQvVi3MXTQTWb to A83uKesNqG6aqDmWtL33HBByxSQAvaghS5yasK3sryYS

Relay: 0.001 SOL to 25dqU2BT7tC3xVFTC6P69phkMyuJoYXSsFT26xuYnexA
Network: localnet
Nonce: 9e64c1QxCB4EWSb3ngecuANYQayEP2bfEzgW3CuQorQe
Valid: until 04:28:40 UTC
```

## Scope

A scope is a registry account that no signer owns. A signer's own program names the scope that
applies to it and passes it to `begin_inner_intent`. The registry checks that the account is a scope
and applies it. The registry trusts its caller for this choice, as it trusts the caller's output
policy. Many accounts can name one scope. The members of a multisig, for example, name one scope
whose authority is the multisig's vault, so no member widens its own limits.

**Account.** A created scope is at `["scope", creator, index]`, with the index as a little-endian
`u16`. A signer's own scope is at `["scope", signer]`. Each one holds the authority, the lock, the
maximum message age, an optional guard and the entries. The creator sets the first authority of a
created scope. The signer is the authority of its own scope. The authority pays the rent of the entries and receives the refund. A
scope account never closes: a missing scope would open, or strand, every account that names it.

The eight-byte `account:ScopeV1` discriminator precedes the 140-byte header. The header stores
the version, lock, two reserved bytes, creator, index, authority, maximum age in seconds,
guard program, guard config, and entry count. Each 400-byte entry holds its 32-byte key,
94-byte rule, rule length, limit count, and four 68-byte limit slots. Empty slots are zero.
An edit identifies the whole entry by its SHA-256. A stale edit cannot select a different entry
after a rule changes or entries move.

**Own scope.** An `Own` identity reads the registry PDA `["scope", system wallet]`. The system
wallet is the wallet's system PDA, which signs ordinary spans. The verifier derives it only when a
span needs the scope. This costs about 3,100 CU for Ed25519 sends and about 5,000 CU for ML-DSA-44.
An unpaid cancel does not derive it. The verifier refuses a span when the account does not exist. A missing
scope is never open and never holds the defaults.

The registry rule `create_own_scope` takes no arguments. Its accounts are the payer, the owner, the
scope defaults, the scope and the system program. Anyone can call it for any owner. It writes the
default entries, the lock `editable`, the maximum age of the defaults, no guard, and the owner as
authority. The caller chooses none of these. A third party who creates the scope early creates the
scope that the owner would create. The rule is idempotent and accepts a prefunded address, so a
front run does not fail the wallet's create transaction. `scope_create` refuses the zero authority.

**Scope defaults.** The registry PDA `["scope defaults"]` holds `ScopeDefaultsV1`: the version, the
maximum age and the entries. It sits beside the config, because the config has a fixed size and the
entries do not. Only the registry admin writes it, with `set_scope_defaults`. A change applies to own
scopes created after it. Existing own scopes do not change. The ship publish step runs
`intents set-scope-defaults` after it applies the definitions. The devnet and localnet defaults
are `org:solana.org` and `org:chewing.glass`. The mainnet default is `org:solana.org`.

An `Own` wallet edits its scope directly with `scope.widen`, `scope.narrow` and the other scope
intents. The system wallet is the authority, so the owner signs one text. No `Migrate` is needed.
A `Migrate` to `Shared(address)` joins a shared scope. `chewing.glass/vector.migrate` 2.0.0 has an
optional `scope`. `vector.account.migrate` 2.0.0 applies when `scope` is present.
`vector.account.migrateOwn` 1.0.0 applies when it is absent.

**Changes.** Registry instructions that the authority signs, each one an intent:

| Intent | Changes |
| :-- | :-- |
| `scope.create` | Creates a scope with an authority, a lock and entries |
| `scope.widen` | Adds entries |
| `scope.narrow` | Removes entries, or replaces an entry's limits with stricter ones |
| `scope.setMaxMessageAge` | The maximum message age |
| `scope.setGuard` | Sets or clears the guard |
| `scope.setLock` | Moves the lock to a stricter value |
| `scope.setAuthority` | The authority |

Each change is an implementation `chewing.glass/intents.scope.<change>` whose program recipe calls
the registry's `build_admin_v1`. The authority, or the creator for `scope.create`, is the signer.
An entry is `<rule>`, or `<rule> where <input> <op> <value> and ...`. The builder reads the
interface version of each limited rule and the mint of each amount limit. It prints each entry from
the parsed values and refuses an entry that prints otherwise, so the message prints the entry as the
registry stores it. An amount is a decimal in its mint's decimals, such as
`amount <= 1.5 and mint == 1111...`. A string value cannot hold `;`, ` and ` or a control character.
The builder refuses a limit on an array input. A change of one value prints the value that it
replaces. `scope.narrow` removes every entry of each named rule, and replaces the limits of the one
entry of each replacement's rule.

The lock is `editable`, `narrowOnly` or `frozen`. `narrowOnly` refuses `scope.widen`, a longer
maximum message age, and a guard that is cleared or replaced. It permits a guard on a scope that
has none. `frozen` refuses every change except `scope.setAuthority`. The text of each
change names every rule and limit, and shows an amount limit in its mint's decimals. The registry
checks a scope when an intent runs, so a narrowed scope refuses an unsent text that it no longer
permits.

An unpaid cancel does not read the scope. It runs nothing as the wallet, so the scope has nothing to
check. An owner under a frozen scope with no entries can still cancel its unsent texts.

A relayed cancel pays the relay fee from the vault, outside any registry check, so no guard counts
it. The verifier accepts it only under an editable own scope with no guard. The owner's key is the
authority of that scope, and an intent under it can pay any relay fee, so the fee gives the key
little that it does not have. The verifier does not read the entries. An editable own scope whose
entries permit no intent still lets a relayed cancel pay a fee. A shared,
`narrowOnly`, `frozen` or guarded scope refuses a relayed cancel, and the owner sends an unpaid cancel.

**Rules.** Three rules of 4.7.2: `org:`, `interface:` and `impl:`. The `wrapper:` rule is deleted.
The entry key is the SHA-256 of the rule, as 4.7.2 defines it, and the check reads the ids only from
registry version accounts. Entries sort by key and then by their limits, so one rule can have
several entries.

**Guard.** A scope can name a guard: a program and its config account. The entries say what an
account may do. The guard adds the checks that need state. The registry calls it around every span
that it checks against the scope:

1. `begin_inner_intent` calls `guard.before` with the vault, the scope, the digest of the intent,
   its interface and implementation ids, and every writable account of the span. The scratch
   account records the guard.
2. The scope guard evaluates the same accounts inside `end_intent`. It counts any declared
   lamport outflow that follows the span. For Vector, the verifier derives that amount from the
   checked transfer after `end_intent`.

- A guard can only refuse. Its caller supplies no signer seeds and refuses a call back into
  itself. The text does not name the guard, because a guard can make a text fail and never selects
  what it does.
- The span gains no instruction and the text gains no line. The transaction gains the guard's
  program, its config and the account's counters.
- The registry defines the guard interface. Any program that implements it can be a scope's guard.
  The calls use the eight-byte `global:before` and `global:after` discriminators. They take the
  read-only scratch, scope and config, the writable counter, the read-only system wallet, and
  the read-only tracked accounts. `before` also takes the account and proof that authenticate
  the wallet. Vector supplies its account and the instructions sysvar.
- The scratch begins its guard region with `ScopeGRD` and a 384-byte `GuardReceiptV1`, then
  holds the registry's assertions. The receipt binds the scope, guard program, config, counter,
  wallet and ordered tracked keys. Its claim holds the version, intent digest, document IDs
  and declared lamport outflow. The guard authenticates the wallet before it changes a counter.
- The signed-text policies end with a Borsh option for the scope address and an option for the
  post-span lamport outflow. That amount lives in the verifier-to-registry CPI data. The signed
  transaction carries it only in the transfer that pays it.

**Limits.** An `interface:` or `impl:` entry holds up to four limits on the intent's inputs. An
`org:` entry holds none.

```rust
#[repr(C)]
pub struct ScopeLimit {
    pub input: [u8; 32],
    pub value: [u8; 32],
    pub op: u8,
    pub value_type: u8,
    pub reserved: [u8; 2],
}
```

- `input` is the SHA-256 of the input's name, so a limit survives a minor version that reorders
  inputs. `op` is `<`, `<=`, `>`, `>=` or `==`.
- An ordered operator applies only to an integer or an amount input. `==` applies to every type. A
  string or bytes input compares by its SHA-256.
- An integer uses its little-endian width with zero padding to 32 bytes. A bool or address uses
  its wire value. An array uses the SHA-256 of its Borsh encoding. The reserved bytes are zero.
- An ordered limit on an amount input requires an `==` limit on the input that names its mint
  (`InputV1.amount_mint`) in the same entry. Without one, a limit of 1,000 would allow 1,000 of
  any mint.
- `scope.create` and `scope.widen` read the interface version account and refuse a limit on an
  input that is missing, or an operator that does not fit the input's type.
- An intent passes an entry when it matches the rule and every limit holds. It passes the scope
  when one entry passes.
- A limit fails when the input has no value in the intent at the check. A private input of a
  shielded intent and an input that a step output fills when it runs both have no value.
- Limits apply to every intent in the tree: flow steps, stated intents and output intents.
- A `scope.narrow` that replaces limits keeps the rule. Each old limit needs a new limit on the
  same input, in the same direction, that is equal or stricter. New limits can be added.
- Limits hold for one intent at a time. Spending over time belongs to the scope's guard.

## Pause

- Each verifier has a pause PDA `["pause"]`. Only the program's upgrade authority creates it, once,
  and it starts unpaused. The pause authority pauses and resumes. The pause admin replaces the pause
  authority. This is the bunker's model (`programs/bunker/src/instructions/pause.rs`).
- Every verifier has the same pause authority and pause admin. The runbook pauses every verifier
  at once.
- An intent `Verify` refuses while paused. The verifier's accounts then cannot act, change their
  scope or migrate.
- An unpaid cancel does not read the pause. It runs no `Passthrough` and moves no funds, and an
  owner must be able to stop signed texts during an incident. The verifier still checks the owner's
  signature over the cancel text and requires the cancel shape.
- A relayed cancel moves the relay fee, so it refuses while paused. The owner then sends an unpaid
  cancel.
- Vector calls `Expand` with the vector account alone, so `Expand` cannot read the pause.
  `Initialize` and `Migrate` into a paused verifier succeed. The account cannot act until the pause
  ends.
- After the pause ends, an unexpired text can run. The maximum message age bounds how long that is.
- Instruction data: a first byte of `0` or `1` is `Verify`. One account with no data is `Expand`.
  The pause instructions use first bytes from `0x80`. `vector-interface` fixes this layout, so the
  verifiers are pinocchio programs, not Anchor programs.

## Registry changes

1. **Scopes**, as above. The scope code of `programs/bunker` and `bunker-text/src/scope` moves to
   the registry. `begin_inner_intent` changes in place to take an optional scope account.
2. **`Valid:` and `Rent:`** come from the registry for inner intents.
3. **Vector definitions**: implementations for `Migrate`, `Withdraw`, `Close` and `CloseNonce`. Each
   one runs only as an intent, so scope controls it. The signed text of `Migrate` names the new
   verifier, a 32-byte public key, scope, and wallet index. A full ML-DSA-44 key does not fit in the
   current Vector `Migrate` transaction.
4. **Remove `label_bunker_vault`**. A Bunker vault uses its PDA signature with `labels.add`
   until Bunker retirement. The Bunker keeps the default label policy.

## `vector-text`

- A parser for the `Passthrough` data. It has property tests (arbitrary input never panics, every
  valid value round-trips) and a Kani proof of the bounds, as `programs/bunker/src/proofs.rs` has.
- The shape checks, the conversion to a span, the text lines, the label book nonce rule, the pause
  state and its handlers, and the `Verify` body, generic over `OwnerScheme`.
- Tests that pin Vector's program ID, the discriminators of `Advance` and `Passthrough`, and the
  offsets of `VectorAccount` and `NonceAccount`, against `vector.so` from Vector's repository.

## Guard program and Squads

- **Guard program**: the first program that implements the scope's guard interface. It replaces
  the wrapper intent of 4.7.5, and phase 3 builds it. It holds no list of intents and no limits on
  inputs.
  - **Config** at `["guard", scope]`, shared by every account that names the scope. **Counters** at
    `["breaker", scope, account]`.
  - **Delay**: an intent with a delay runs only after a `guard.schedule` intent names its digest,
    and the delay has passed.
  - **Cooldown**: the shortest time between two runs of one interface.
  - **Circuit breaker**: the loss of each mint in a window that decays linearly, as an amount or a
    percent. This is the logic of Helium's circuit breaker, without Helium code. `guard.before`
    records the balance of each writable account of the span that the account owns, by mint.
    It reads SPL Token and Token-2022 accounts from the same base layout of 165 bytes.
    `guard.after` nets them per mint. Value that moves between two accounts of the account is no
    loss. It counts as a loss when it leaves either one.
    A cap can use a fixed amount or basis points of the measured starting holdings. The guard
    rounds remaining debt up and the permitted amount down. A mint without a cap permits zero loss.
  - **Authority changes**: a delegate that a span approves counts as a loss of its allowance. An
    account whose owner or close authority moves away counts as a loss of its whole balance. So
    does the system PDA after an `Assign`. These rules apply to SPL Token and Token-2022 accounts.
  - Only the scope's authority changes the config. The guard reads the scope's lock: under
    `narrowOnly` a change only tightens, and under `frozen` nothing changes.
    Under `narrowOnly`, the guard creates a missing config only while the scope does not name it as
    its guard. The authority creates the config before `scope.setGuard`.
  - The holdings and breaker counters use the system PDA. Each flow step has its own guard check.
    A sponsor creates the counter before a wallet uses the guard. The counter keeps eight
    mint caps, eight interface timing records, up to eight scheduled digests and up to 64
    holdings in the active snapshot. Scheduling consumes a digest only when execution succeeds.
    A scheduled digest expires after its validity window, at most 30 days. An expired digest frees
    its slot. The scope authority cancels a digest with `ScopeCan`.
    The guard counts the lamports of the wallet's Vector account as wallet SOL. The count includes
    the rent reserve, because `Close` takes it.
    The guard counts native SOL, recognized native authorities, and SPL Token and Token-2022
    holdings. It refuses a writable Token-2022 account that is not a token account, such as a mint.
    It does not measure mint-level powers, such as a permanent delegate, a transfer fee or
    confidential balances.
  - For a relay payment, include the system PDA in the guard's lamport measurements even if the
    primary span does not write it. The guard adds the declared lamport outflow to the span loss.
    The primary intent's `end_intent` evaluates its assertions before payment.
  - The scope keeps out the Vector definitions unless its authority adds them, so a guarded
    account cannot migrate away from the guard.
- **Squads builder (4.7.1)**: no change. A Vector member is five frames deep: `Passthrough`, Squads,
  `squads-builder`, the registry, the builder. That equals a bunker member today. A member's scope
  and limits apply to each stored intent that its vote output intents. `Passthrough` takes at most 64
  accounts for each instruction. Phase 0 measures the largest Squads `execute` against that limit.
- A scope binds only a signer that acts through intents alone. A Squads vault or a keypair signs
  raw transactions, so a scope does not bind it.

## Offchain

- The text review of the wallet reads accounts from two independent RPC providers on mainnet. Devnet
  uses one provider, the same RPC that reads the chain. The verifier checks that it reports the
  devnet genesis hash.
- `crates/sdk/planner`, `tooling/service`, `crates/sdk/check-call`: build the Vector transaction, and check
  the Kora relay (`relay_payer`) for the new shape. The relay admits a flow that pays the fee once, in
  its last step.
- Envelopes: an Ed25519 owner's wallet can sign the text inside a Solana off-chain message v0 or v1.
  `@intents/verifier`'s `vectorSignedMessage` reads the signed bytes back to the message header.
  The submit carries that header as `envelope`, and `VectorCall::signed_text` checks it against the
  text and the owner. The service and the ML-DSA-44 verifier refuse an envelope of an ML-DSA-44 owner.
- `apps/wallet`, `apps/intents-playground`, the bunker routes of `tooling/service`: Vector accounts
  and scopes. The wallet and playground can open another index for the same key and scope and
  assign each wallet a label. The wallet renders each limit from the interface's input names
  and types.
- Discovery lists only wallets that the owner can account for. It derives indexes 0 through the
  client's known upper index for `Own` and for each shared scope that the owner joined. The own wallets derive from `(verifier, key, Own, index)`.
  One `getMultipleAccounts` fetch loads the derived addresses. It adds the wallets that the owner
  created or rotated to: the client records them, and the service indexes each `Migrate` that the
  wallet signed. Discovery uses no `getProgramAccounts`. Anyone can create a wallet for any key
  under a scope that they control. A scan would list that wallet as the owner's.
- Wallet creation sends Vector `Initialize` and `create_own_scope` in one transaction with one payer.
  `Initialize` stays permissionless, so the create needs no owner signature. A creator can name an
  existing shared scope instead. The service checks that it is a registry scope before it builds the
  transaction. A creator can choose custom entries. The wallet then starts with the defaults.
- Opening a bunker is the create and one signed text. The text is the flow of `bunker.open`, which
  writes the wallet's name in its own label book (`Bunker <index>` or the name that the owner types),
  and of `scope.widen` and `scope.narrow` when the owner chose custom entries. The client builds it
  with `openBunkerPlan`. The create takes an optional `fundLamports`, which the payer sends to the
  system wallet in the same transaction. The system wallet then pays the rent of the label book and
  of the added entries, and the relay fee, under the `Rent:` cap of the text. A shared scope that
  permits neither `org:chewing.glass`, `interface:chewing.glass/bunker.open` nor
  `impl:chewing.glass/intents.bunker.open` gets no open step, because its rules refuse the text. The
  wallet keeps the label that its index names. The default scope of devnet and localnet permits it.
  The default scope of mainnet holds only `org:solana.org`, so a mainnet default needs a
  `solana.org` implementation of `bunker.open`, or the entry `org:chewing.glass`. A plan with several intents is one atomic flow text, so the owner signs once. The client refuses a custom set that removes every entry that
  permits `scope.widen`. The creation transaction never writes custom entries, because the own scope
  address commits only to its owner. A creator that chose the entries could strand the wallet.
  A `migrateOwn` needs the own scope. When the account is missing, the service puts `create_own_scope`
  before the signed instructions of the same transaction. A flow cannot hold it as a step, because
  `Migrate` signs as the Vector account and `create_own_scope` runs as the system wallet, and one
  flow has one signing mode. The instruction has fixed content, so the text omits it. `prepare`
  lists it in `alsoRuns`, and the wallet shows the line beside the text. A `Migrate` to a shared
  scope refuses an account that is not a registry scope. It also registers the guard counter when
  the scope has a guard and the wallet has none.
- The wallet's scope page shows the scope with its authority, lock, maximum message age, guard and
  rules. It writes each limit from the input names and types of the rule's interface. Each action is
  one reviewed text. "Use the own scope" and "Join a shared scope" send a `Migrate`. "Edit" sends the
  chosen `scope.*` intents as one flow, ordered so the widen runs first and the authority change
  runs last. The page disables the edit and names the authority when another account governs the
  scope. No scope route exists besides `prepare` and `submit`.
- `POST /v1/vector-wallets/discover` takes `{owner, scheme, through, scopes, wallets}`. `wallets`
  holds the addresses that the client recorded. `submit` records each `Migrate` as a claim that
  expires after one hour. Discovery reads each claimed account and indexes it only when its landed
  verifier and key are the owner's. One `getMultipleAccounts` loads at most 100 addresses. A wallet
  is listed only when its current verifier and key are the owner's, and its scope is `Own` or one of
  `scopes`. The index refuses a new key past 1,024 keys and a new wallet past 16 for each key.
- Before the owner signs, the wallet reviews the text in `@intents/verifier`
  (`reviewVectorText`). `prepare` returns the unsigned transaction with a zero blockhash. The
  review compiles the plan, compares it with that transaction, renders the text as `vector-text`
  does and compares the bytes. It reads the owner key, the nonce, the scope and the clock from the
  signer's own RPC. The service chooses the validity window and the relay fee, and the review
  shows them as such. The fee payer signs the transaction from `submit` without a review.
- The service sets the system wallet as the rent payer of every Vector text. `prepare` refuses a
  plan that needs more SOL for rent and the relay fee than the system wallet holds. A vote on a stored transaction without checks
  fails with `UncheckedOutput`, because Vector passes `UncheckedOutputs::Refused`.
- The service compiles every Vector transaction as v1 (SIMD-0385): create, setup, the signature
  buffer, and `submit` on both the direct and the relay path. A v1 message has no lookup tables, so
  a direct `submit` that names a lookup table compiles v0. A Vector propose of a stored Squads
  transfer is 2,189 bytes, which fits the 4,096 bytes of a v1 transaction.
- Kora at the pinned revision `938b9b2` signs v1 transactions. It refuses a v1 config that leaves
  the compute unit limit or the loaded accounts data limit at zero. `RELAY_BUDGET` therefore sets
  the largest loaded accounts data limit, and the gateway refuses any other value.
- The wallet builds its own transfers as v1 messages with `@solana/kit`. It reads the signers of a
  service message of any version from `@intents/client/transaction-layout`.
- The verifier flow tags `BEGIN_FLOW_STEP` and `FLOW_INVOCATION` are in `intents_spec::registry::vector_flow`.
  `vector-text`, the service history and the WebAssembly verifier use them from there.
- The create, discover, prepare and submit routes take an optional `scheme`, `"ed25519"` (default)
  or `"mlDsa44"`. An ML-DSA-44 owner is the base64 public key of 1,312 bytes. Create returns
  `messages`: the key write as a v1 message (1,577 bytes), then two expand messages (261 bytes
  each), which land in order. `prepare` builds the call with the signature inline. It measures the
  signed transaction with the 2,420 signature bytes. When it fits in 4,096 bytes, `submit` answers
  the Verify with the signature in it, and a send is one transaction. A relayed send of this kind
  is 3,324 bytes and uses 364,105 CU. When it does not fit, `prepare` builds the call with a
  signature buffer, and `submit` also answers `signatureBufferMessages` (one v1 message that opens
  the buffer and writes the signature) and `closeMessageBytes`. That send is three transactions.
  A relayed text that needs the buffer names `signatureWriter`, the page's own payer. The payer
  writes and funds the buffer, Kora sends the `Verify` that reads it, and the payer closes it.
  Without `signatureWriter` the relay refuses the text, and the client sends it again without
  `relay`. `setup` takes Ed25519 owners only. `e2e/vector.mjs` runs both schemes on a surfnet. The create needs about
  0.16 SOL of rent.
- `POST /v1/vector-wallets/cancel` takes `{wallet, lane, payer, relay}` for both schemes. It returns
  the cancel text and a preview that `submit` finishes as it finishes an intent. Without `relay`,
  the payer signs and pays. With `relay`, the request names no payer. The text has a `Relay:` line,
  the vault pays the fee inside the signed text, and Kora sends the cancel. The service refuses a
  relayed cancel when the scope is shared, not editable or guarded, or when the verifier is paused.
  The refusal says to send an unpaid cancel, which has no such condition. Without `lane` the cancel
  moves the main nonce. The wallet's account menu has "Cancel unsent texts". The wallet
  renders the cancel text from the nonce that its own RPC reads. It reads the transaction with
  `reviewVectorCancel` and refuses a payment other than the relay fee that the text states. It sends
  an unpaid cancel when the service refuses the relay. The wallet port keeps this feature.
- A wallet checks that a new key signs a test message before it builds a `Migrate`. `Migrate` does
  not require a signature from the new key.
- `e2e/vector.mjs` runs a Migrate on a surfnet. A new key signs a test message, and the script
  verifies it. The old owner signs the `Migrate`, and the new key then sends from the wallet.
  Discovery lists the wallet for the new key and no longer for the old key. A `Migrate` plan has
  no label book, because the Vector account signs it and not the system wallet.
- `e2e/vector.mjs` fails when Kora is missing. `e2e/run-all.sh --build` builds Kora.
  `programs/tools/deploy-surfnet.mjs` places the text verifiers and the scope guard with the other
  programs.
- An intent that creates an account, such as a mint, needs the signature of a key that the caller
  generated. `VectorCall::from_plan` lists these keys in `new_signers`. It refuses a planned
  instruction that it cannot place, a new signer that does not sign the `Passthrough`, and a
  signer other than the fee payer and the new signers.
- The review answers a `commitment`. It is the prepared transaction without its blockhash, budget,
  message account and owner signature. `approveVectorRelay` takes the cluster and the wallet that
  the page reviewed, and builds an `ApprovedRelayTransaction` only for a submitted transaction with
  the same commitment and the owner's signature. A generated key signs only that transaction, and
  only for one commitment. `sign_new_accounts` in `crates/sdk/client` makes the same check. A co-signed
  transaction pays no priority fee.
- `HeldSignature::locate` finds the owner's signature as the verifier does. The wallet's identity on
  chain gives the scheme, never the request. An Ed25519 signature is the last 64 bytes of the
  `Verify` data. An ML-DSA-44 signature is the data of the account after the nonce slot when the
  verifier owns a 2,420-byte account there, and otherwise the last 2,420 bytes. The commitment keeps
  the address of the buffer, and the review admits only the buffer of the fee payer, or of
  `signatureWriter` for a relay. The page approves only after it reads the owner's signature in that
  buffer. Only the writer can change or close the buffer.
- `submit` answers `coSigners`. With a relay and a new key or a signature buffer, it returns the
  message and does not send it. `POST /v1/vector-wallets/relay` takes
  `{messageBytes, signatures, signatureWriter}`. Kora signs first, and each other signer needs its
  own signature, for at most two signers. The gateway reads the account after the nonce slot of an
  ML-DSA-44 `Verify`. When it is a buffer, the gateway admits it only as the buffer of
  `signatureWriter`, and never as a buffer of Kora.
- `e2e/vector.mjs` creates a Token-2022 mint with metadata and a generated key on a surfnet. The
  transaction is a v1 message that is larger than a legacy transaction. It lands through Kora and
  `/v1/vector-wallets/relay`. The verifier refuses a changed transaction before the key signs. The
  relay refuses a priority fee. An ML-DSA-44 owner mints the same way: inline at 3,795 bytes and
  473,361 CU, and with a long metadata URI through the buffer at 2,059 bytes and 516,213 CU.
- These sends are still direct: a `Migrate`, and a text that the relay refuses and that has no new
  key, such as the cancel of a shared or guarded scope. A relay that needs more than 1,400,000 CU, the
  runtime maximum, fails in Kora's simulation and lands nothing. A flow of six ML-DSA-44 SOL sends
  lands through the relay with a signature buffer. On the hosted devnet service it uses 1,050,709 CU
  and a 2,112-byte message. A relayed inline mint uses 479,948 CU, and a long-URI buffered mint
  525,251 CU.
- `bunker-text` keeps the off-chain renderer of the lines that remain. The private bunker in the
  intents ring program uses `bunker-text` and not the bunker program, so this plan does not change
  it.

## Phases

| Phase | Work | Done when |
| :-- | :-- | :-- |
| 0. Measure | Transaction sizes, CU, and the 64-account limit for the largest Squads `execute` and Kamino entry. | The measurements are in this file. |
| 1. Verifier | `vector-text`, `text-ed25519` and pause, in LiteSVM against `vector.so` | SOL and USDC transfers and an atomic relay payment land from text. Wrong signer modes, mixed spans, extra passthroughs and replays fail. |
| 2. Registry | Scopes with limits, locks and the guard interface, `Valid:` and `Rent:`, Vector definitions, no `label_bunker_vault` | Vector ports of the Bunker scope cases in `programs/core/registry/tests/registry/squads/scope.rs` pass. A transfer over its limit, of another mint, or with an input that has no value fails. Two members that name one scope are bound by it, and neither can widen it. |
| 3. Guard | The guard program: config, counters, delay with `guard.schedule`, cooldown, circuit breaker | A transfer over the breaker fails, and the same transfer after the window decays lands. A run before its delay or inside its cooldown fails. A loss through an intermediate account, an approved delegate, a moved owner or close authority, or an `Assign` counts. A guarded USDC transfer's transaction size and CU are in this file. |
| 4. Offchain | Service, planner, Kora, wallet, playground | The e2e passes on surfnet, and the devnet wallet sends from a Vector account |
| 5. ML-DSA-44 | `text-mldsa44`, its `Expand`, a signature buffer | A port of `programs/bunker/tests/ml_dsa_44.rs` passes |
| 6. Squads | Squads tests with a Vector member, guarded and not | `programs/core/registry/tests/registry/squads` passes with a Vector member |
| 7. Delete the bunker | Remove the bunker program, `compact-invocation`, `definitions/bunker`, the bunker routes, and the bunker parts of `inner-intent` and `bunker-text`. Close the devnet program. | No code names the bunker |
| 8. Review | Threat model, security review, audit of the verifiers, `vector-text`, the scope code and the guard | Sign-off |

## Dependency on Vector (SDLC §11)

| If Vector | Then | Response |
| :-- | :-- | :-- |
| is upgraded | The new core can spend from its PDAs, including while the text verifiers are paused | Monitor the program data hash on devnet. Freeze the reviewed core before mainnet. |
| has a bug | Every account is exposed | Vector 2.0 is audited before mainnet |
| changes the layout of `Advance` or `Passthrough` | The verifiers refuse, and the pinned tests fail | New verifier builds |
| goes away | Nothing changes. A deployed program stays. | None |

Gates before mainnet: Vector 2.0 is audited and deployed, its core is frozen or a fixed version is
pinned, and the security review of phase 8 signs off.

Before mainnet launch, the scope and Vector definitions must move from `chewing.glass` to
`solana.org`, or the mainnet defaults must include `org:chewing.glass`. Otherwise a new mainnet
wallet cannot edit its scope. The withdraw definition `chewing.glass/vector.account.withdraw` 1.1.0
applies only when the Vector program owns the source, so a SOL send from a system wallet resolves to
`system.token.transfer` alone.

## Threats specific to scopes

| Threat | Control |
| :-- | :-- |
| A request names a wider scope | The verifier reads the scope address from the identity, never from the args |
| A member widens a shared scope | Only the scope's authority changes it |
| A member moves to a wider scope | Moving is a `Migrate`, which runs only as an intent that the current scope permits |
| A compromised authority widens every member | Inherent to a shared scope. The lock bounds it: `narrowOnly` and `frozen` refuse a widening. |
| A closed scope opens or strands its members | A scope account never closes |
| A third party creates a wallet's own scope first | `create_own_scope` fixes the content and is idempotent. The scope equals the one that the owner would create. |
| The registry admin changes the scope defaults | A change applies only to scopes created later. The admin is the registry's trust root. Each wallet can narrow its scope. |
| A wallet migrates to `Own` before its scope exists | The verifier refuses every span until anyone creates the scope, which needs no owner. The service refuses such a `Migrate`. |
| A missing own scope opens a wallet | The verifier refuses the span. |
| A limit on an amount ignores the mint | An ordered amount limit requires an `==` limit on its mint |
| A limit names an input that the intent does not fill | The limit fails |
| A span runs without the scope's guard | The registry brackets the span with the configured guard. The verifier derives the declared outflow from the transfer after the span. |
| A guarded account drops or swaps its guard | Clearing or replacing the guard widens, so `narrowOnly` and `frozen` refuse it |
| A guard changes a span account | The registry passes span accounts read-only and strips their signer flags. The guard writes only its own counters. |
| Value leaves through an account that the breaker does not read | The guard reads every writable account of the span, which the registry passes. A delegate, an owner change and an `Assign` count as losses. |
| A relay changes or reorders a flow step | The signature covers the ordered step text. The execution check compares each staged step with its signed preview. |
| An earlier step changes the context of a later step | A later check revalidates the span and recomputes its text against current state. A text change fails the transaction. |
| Someone creates a wallet for an owner's key under a scope that they control | The wallet derives only from that scope, so it takes no address that the owner uses. An `Own` wallet derives from the owner's own scope, so it is the owner's wallet, and `Initialize` is idempotent. Discovery never lists it, because discovery derives addresses and uses no scan. |
| A relay runs an operation with a cancel signature | The verifier requires the cancel shape: no other `Advance` runs, and no `Passthrough` names the wallet. No intent text equals a cancel text. |
| A cancel bypasses a frozen scope or a pause | A cancel only moves the nonce that its `Advance` names. It moves no funds and changes no scope, key, identity or verifier. |
| A relay holds a signed cancel | The cancel text binds only the nonce, so any payer can land the same signature. |
| A relay changes the payment or moves it into the intent span | The verifier checks the exact tail and binds its amount and payer to the owner's signature. The registry checks the primary span. |

## Internal review

The phase 8 review found no path that moves funds or changes a wallet without an owner signature
over the exact text. It found no replay and no scope widening under `narrowOnly` or `frozen`.

| Finding | Severity | State |
| :-- | :-- | :-- |
| The breaker measures only native SOL, SPL Token and Token-2022 holdings. A mint authority, an upgrade authority or a program position reads as zero. | Medium | Open. A guarded scope admits only the interfaces whose value the breaker measures. |
| Delay and cooldown apply to the outer interface only. Another interface that moves the same value skips them. | Medium | Open. A delay binds an interface, not a value. |
| The Vector account's lamports were not measured. | Low | Fixed. The guard counts all of them, rent reserve included. |
| A scheduled digest never expired and could not be cancelled. | Low | Fixed. A digest expires after its window, and `ScopeCan` cancels it. |
| A percent cap uses the starting balance of the span's accounts, not the whole wallet. | Low | Open. |
| A verifier build without a cluster feature signs `Network: localnet`. | Low | Fixed. The `mainnet` feature exists, and `devnet` with `mainnet` does not compile. |
| `CloseNonce` drains a nonce account without a counted loss. | Low | Open. |
| The breaker does not measure Token-2022 mint-level powers or extensions: a permanent delegate, a transfer fee, confidential balances or a transfer hook. A permanent delegate moves a guarded balance without a span. | Medium | Open. |

The external audit must still cover:

- Vector 2.0, and the freeze of its core.
- The registry's `begin_inner_intent`, `end_intent`, `raise_writes` and `check_guarded`, and the
  assertion snapshots against `end_intent`.
- That each rendered text names exactly one operation, including flow text, the relay text
  around `Valid:` and the cancel text.
- That a cancel transaction runs nothing as the wallet.
- `sol_controllers` and `AccountState::of` for each native account kind.
- Whether an approved implementation can send to a recipient that the key chooses.
- The offchain envelopes `SignedForm` v0 and v1, and the ML-DSA-44 message hash.
- The custody of the pause keys.

## Estimate

| | Lines |
| :-- | :-- |
| Bunker program | −3,130 |
| `vector-text`, pause included | +500 |
| Verifiers | +40 to +100 each |
| Registry: scopes moved from the bunker, limits, locks, the guard calls, `Valid:` and `Rent:`, less `label_bunker_vault` | +800 |
| Net, without the guard | about −1,700 |
| Guard program, new | +800 to +1,200 |
