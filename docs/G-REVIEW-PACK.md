# G-Review Evidence Pack — DPlayX Rust (prepared, NOT signed off)

Prepared: 2026-12-13, at code HEAD 9c98e55 (P1 doc cleanup).
Status: PREPARED FOR OWNER REVIEW. Nothing in this pack is signed
off. All RTM rows remain Draft-partial and all gates except those
already recorded by DEC remain open/unrecorded until the project
owner records a new DEC. The AI does not self-sign (handover P5).

Sources: AI_HANDOVER.md sections 4-5 (counted 2026-12-13),
docs/DOC-012 (RTM), docs/DOC-018 (EV-001..065),
docs/DOC-019 (compatibility matrix, P1-updated),
docs/DOC-020 (limitations register, 24 entries).

## 1. Requirement evidence (RTM denominators)

- RTM rows: 56 total. Out of scope: 1 (REQ-F-003 DP8, DEC-007;
  excluded from pending, not counted as done).
- In scope: 55. Clean PASS evidence: 12. Partial: 43.
- Evidence-weighted estimate (partial = 0.5): ~61% (60.9%).
  Pending evidence-weighted: ~39%.
- Formal closure: 0/55. Every in-scope row is Draft-partial,
  including the 12 PASS rows. Sign-off pending: 55/55.

## 2. Gates (18)

- Closed: 1 (G1, DEC-001 blueprint approved).
- N/A: 1 (G12).
- Open: 6 (G3, G9, G11, G13, G14, G16).
- Unrecorded: 10 (G2, G4, G5, G6, G7, G8, G10, G15, G17, G18).
  Unrecorded is not closed; never infer sign-off.
- Stable (18.1): not reached, no formal score. Only criteria
  #7 (DP8 none) and #16 (DOC-020 published) visibly met on paper.

## 3. Evidence register

EV-001..EV-065 complete, no gaps (docs/DOC-018).
Latest entries:
- EV-064: bug-hunt report items 1-3 fixed (unwrap audit ->
  pattern matching, JOIN Guest documented #21, QUEUEFULL
  registered #20), commit c5c2144, Windows CI 49136045354.
- EV-065: bug hunt 2 peer-replication hardening (remote name/
  entity caps, owner-authorized peer group ops, remote parent
  cycle guard, relay gating), commit 6725794, Windows CI
  49158261127. DOC-020 #22 registers the bounds.

## 4. Compatibility and limitations pointers

- DOC-019: living compatibility matrix (P1-updated to
  EV-052..054/056/061/062). Oracle differential was executed on
  the self-hosted oracle PC; Wine/hosted differential remains
  unavailable. Commercial game exercised to title/main menu on
  genuine Windows (EV-061/062), multiplayer beyond menu not
  yet driven (EV-063).
- DOC-020 items (24) by first line:
  1 DirectPlay 8 not implemented (DEC-007, Unsupported);
  2 DPX1 wire format is a Dev COMPATIBILITY-DECISION;
  3 Single shared inbound queue (Accepted);
  4 Oversized messages over the DPX1 cap;
  5 Client targeted sends relay through the host;
  6 Lobby slots 0-18 exposed, >=19 not exposed (UNKNOWN arity);
  7 Create*/StartSession Open-state guards follow our own model;
  8 SendChatMessage DPCHAT.dwSize validation;
  9 alloc_id exhaustion returns the 0 sentinel;
  9a Platform floor Windows 10 (Rust std imports);
  9b Legacy Enumerate returns only the TCP/IP provider;
  10 UDP source addresses trusted after JOIN registration;
  11 No rate limiting on JOIN/DISCOVER;
  12 Oracle runtime differential partial (oracle PC executed);
  13 Commercial application at menu level only (EV-061/062);
  14 Windows perf baselines recorded (EV-056/EV-054);
  15 Clean-machine install test pending (OPS-002);
  16 Builds not byte-reproducible (hashes recorded per build);
  17 Oracle differential divergences retained (EV-052..054);
  18 COM activation proven only via lifecycle + direct factory;
  19 Oracle differential harness reached 46/68 (crash, EV-054);
  20 QUEUEFULL inferred, not oracle-measured (COMPATIBILITY-
     DECISION candidate);
  21 JOIN placeholder name "Guest" (Accepted, API ordering);
  22 Peer group replication owner-only and remotely capped
     (Accepted security bound; oracle semantics unprobed).

## 5. COMPATIBILITY-DECISION candidates for this review

From DOC-020 #17: QI singleton-pointer identity/refcount model
(oracle: distinct subobjects); DPID allocation sequential-from-1
(oracle: large allocation ids); DPCAPS dwMaxBufferSize catalogue
u32::MAX (oracle TCP/IP SP: 0xFFC7); GetPlayerAddress 105-byte
catalogue blob (oracle real TCP/IP blob: 142 bytes); slot18
pre-Open bad-id code (ours DPERR_INVALIDPLAYER, oracle 4A
E_NOTIMPL); slot13 NULL-desc enumeration (oracle E_INVALIDARG);
slot17 message counting (oracle also counts system messages).
Plus: #20 QUEUEFULL value/caps (ours, EV-055), #22 peer group
authorization bound and its owner-0/other-owner replication
caveat, and #2 DPX1-not-oracle-wire (already a Dev decision).

## 6. Release readiness (P7) — verified candidate, NOT published

Candidate artifact (latest green CI at preparation):
- Run 49181268700 (commit 9c98e55), job windows-native,
  artifact windows-native-evidence, concluding success
  (smoke FAILS=0, nettest, registration lifecycle, perf).
- dplayx.dll: 553472 bytes, SHA-256
  912cad0a0dc398bc30f7af034163bc42d5610d753705447a8d9a109747e29ca2
- REA inspect-native-exports (ev_87773655e4c8a6e11ccb13960d21df03220b4883432872c376c63fceddaec9b8):
  ordinals 1-11 in exact oracle order (1 DirectPlayCreate ...
  9 DirectPlayEnumerate ... 11 gdwDPlaySPRefCount).
- REA inspect-pe-imports: KERNEL32, ADVAPI32, WS2_32, ntdll,
  bcryptprimitives, api-ms-win-core-synch-l1-2-0; no
  VCRUNTIME140 import (static CRT, matches CRT_STATIC_OK).
- Current publication state: 0 releases, 0 tags (the earlier
  v0.0.1-dev release was removed as not ready).
If the owner says go (P7): `gh release create v0.0.1-dev <dll>`
with the SHA-256 above in the notes, read back with
`gh release view`, then update README release/run-id lines in
the same commit. Never release on AI initiative.

## 7. Pending queue after this pack (AI_HANDOVER section 5)

- P1 Doc cleanup: DONE (commit 9c98e55).
- P2 Legacy-Windows oracle environment (G3/G9/G11): blocked on
  owner providing a machine. First step: repeat phase22
  differential with winetest.exe oracle+ours side-by-side.
- P3 Clean-machine COM activation (OPS-002/COM-006, G9/G16):
  blocked on a clean, elevated Windows machine. Hosted runner
  re-tried 2026-12-13: CoCreate 0x80040154 (orphaned HKLM,
  EV-038) — still unavailable there.
- P4 Real-game multiplayer (G13): blocked on interactive/HID
  session (two machines or game+DPX1 peer) and the dispatch-time
  game_url input. Synthetic hosted input exhausted (EV-063).
- P5 Formal G-review/RTM closure: this pack is the preparation;
  sign-off blocked on owner (record as new DEC).
- P6 DPX1 v2 design (reliability, fragmentation, JOIN
  token/HMAC, lobby subgroup propagation): blocked on P2+P4
  (DEC-008) — do not start before that evidence.
- P7 Re-release 0.0.1-dev: candidate verified in section 6;
  blocked on owner go/no-go.
- P8 Lobby slots 19+ and modem/serial providers: blocked on
  P2 oracle evidence (arity/semantics UNKNOWN; do not guess).
- Architecture decision (bug-hunt report item 5): decide at
  this review whether to (A) fill the empty scaffold crates by
  moving real code in (natural during P6 v2 design), or
  (B) collapse the empty workspace crates now, keeping
  com-runtime + win32-abi + dplay-types + dll. Recommendation:
  record the decision at this review, execute it with P6
  design (option A timing) unless the owner prefers B now.
  Scaffolds are currently documented placeholders; DP_VTABLE
  in com-runtime is the shipped truth (0 stub call sites).

## 8. Review outcome (owner completes)

Date: ____________  Reviewer/owner: ____________
Gates signed off (list): ____________
P7 release decision (go / not yet): ____________
Architecture decision (A / B): ____________
New DEC number recorded: ____________
Notes: ____________

Until this section is completed and recorded as a DEC, every
status in sections 1-2 remains exactly as stated there:
Draft-partial, unsigned, unrecorded where unrecorded.
