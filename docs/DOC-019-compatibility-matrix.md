# DOC-019 Compatibility Matrix — DPlayX Rust

Document ID: DPLAYX-SDLC-001 / DOC-019
Version: 0.1 (created in Phase 17 pass, EV-037 — 2026-12-12)
Model: blueprint §19 (living matrix) and §18.2 status vocabulary.
Rule: a combination is listed as tested only with executed evidence;
everything else is marked accordingly. No status above the evidence.

Environments exercised:
- Wine 9.0 WoW64 (prefix wp-test), clean-env recipe (DEC-005) — non-referee
- GitHub Actions windows-latest (genuine Microsoft Windows, MSVC) — EV-028,
  phase14-windows-native.txt (runs 48944686707, 48949359337, 48949504503,
  48949665283, 48950279445 and the final head run). Dev freeze v0.0.1-dev
  (DEC-008, 2026-12-13): run 49071375102 fully green incl. perf harness;
  see EV-056..060 and evidence/tests/phase24-windows-ci.txt. COM activation
  remains undemonstrated on this image (orphaned HKLM, EV-038).
- Linux host unit tests (cargo test --workspace)

| Dimension | Record |
|---|---|
| Windows version | Tested: windows-latest CI image (exact build per run logs); Wine 9.0 prefix. Minimum supported OS: Windows 10 — the Rust std runtime imports bcryptprimitives.dll (ProcessPrng, Win10+) and api-ms-win-core-synch-l1-2-0.dll (WaitOnAddress, Win8+), so LoadLibrary fails on Windows 7/8 (EV-048) |
| Process architecture | x86 (PE32 i386 DLL + harnesses) on x64 Windows WoW64 |
| Runtime generation | DirectPlay 2/3/4 + Lobby (DP8: see below) |
| Interface | IID_IDirectPlay4A (53 slots) primary; QI whitelist DP/2/2A/3/3A/4/4A |
| Method coverage | All 53 DP4A slots implemented, 0 stubs (EV-025) |
| Provider | MODEM/TCPIP-native records via DirectPlayCreate guid (archive behavior); transport = DPX1 UDP (Dev COMPATIBILITY-DECISION, not oracle wire) |
| Transport | Local loopback queue; UDP 47747 host/client (Phase 11) |
| Network mode | Local + LAN (two-process on one host; broadcast/loopback discovery) |
| Session mode | Hosting (CREATE), Joined (JOIN), Idle/Closed guards (EV-033..036) |
| Test result | winetest 72 checks PASS (FAILS=0) on Windows CI + Wine; nettest ping/pong ok=true both (EV-056; EV-062 runs) |
| Reference comparison | Static: exports/ordinals/imports vs oracle fb780f60 — match (phase14-oracle-crosscheck.txt). Runtime: oracle differential executed on the self-hosted oracle PC (EV-052..054, phase22; 46/68 harness checks, DOC-020 #17-19 divergences retained). Wine/hosted-CI runtime differential remains unavailable (oracle Create fails under Wine, DPERR_UNAVAILABLE/no SPs; CI images lack System32 dplayx.dll) — repeat needs the legacy oracle environment (P2) |
| Application | Stronghold Crusader Extreme HD 1.41(a) (user's own GOG copy) exercised on genuine Windows CI with our DLL: title-entry menu alive (EV-061), full main menu driven incl. Multiplayer entry point reached (EV-062); gameplay/multiplayer beyond menu entry not yet driven (EV-063). Harnesses winetest/nettest/perf also exercised (EV-056) |
| Evidence | EV-001..EV-065 (docs/DOC-018-evidence-register.md) |

Per-area status (§18.2 vocabulary):

| Area | Status | Basis |
|---|---|---|
| DLL identity/exports (ordinals 1–11) | Reference-tested (static) | EV-001/EV-015 oracle parity; fix-export-ordinals --check on oracle and ours |
| COM QI/factory/AddRef/Release | Unit-tested + Wine/CI runtime | EV-022..025, phase14 CI runs |
| DP4A session/player/group lifecycle | Unit-tested + Wine/CI runtime | EV-023/024/025; guards EV-033..036 |
| Messaging Send/Receive/SendEx/cancel | Unit-tested + Wine/CI + two-process | EV-024, EV-026, EV-031/032 |
| DestroyPlayer peer cleanup; Open transport rollback; JOIN password gate | Unit-tested + Wine + real-Windows CI (run 48961944429) | EV-039, EV-040, EV-041 (Phase 19) |
| DPCAPS_ISHOST while hosting; GetCaps size-probe contract; lobby E_NOTIMPL stubs | Unit-tested + Wine smoke | EV-049, EV-050, EV-051 (Phase 21, third-party SHC field reports) |
| Real-game interop (Stronghold Crusader HD) | Unit-tested + genuine-Windows CI runtime (menu level) | Our DLL run in the retail game by us on windows-latest: title-entry menu alive (EV-061), full main menu driven (EV-062); multiplayer entry not reliably drivable via synthetic input in CI (EV-063). Earlier third-party field reports retained (phase21-zips.txt); SHC imports only DPLAYX Ordinal 1 (evidence/interfaces/shc-game-imports.txt) |
| Lobby QI + EnumAddress (slot 5) | Unit-tested + Wine/CI runtime | EV-023; slots >=19 UNKNOWN arity, not exposed |
| DirectPlayLobbyCreateA/W exports | Unit-tested (EV-035) | Returns singleton lobby; oracle differential pending |
| DirectPlayEnumerate* | Unit-tested; single TCP/IP provider archive-observed | EV-035 verification |
| DPX1 UDP transport | Interoperability-tested (our own two endpoints) | EV-026 + EV-035 relay; NOT oracle-wire compatible (Dev decision) |
| Registry install/unregister | OBSERVED on real Windows CI (EV-038, run 48960304983); Wine-tested earlier (EV-037) | DllRegisterServer writes both HKCU CLSID keys, unregister removes. COM activation via registry still inconclusive on the CI image (orphaned HKLM registration + non-elevated token, EV-038) — clean-machine proof pending (OPS-002) |
| Static CRT / clean load | Verified Wine + CI | No VCRUNTIME140 import (EV-035); clean-machine test still pending (OPS-002) |
| DirectPlay 8 | Unsupported (DEC-007) | Deliberately out of declared scope; inventory only |
| Oracle runtime differential | Reference-tested (oracle PC, partial) | Executed on self-hosted oracle PC (EV-052..054): differential fixes landed; retained divergences in DOC-020 #17-19, harness crash at 46/68 (DOC-020 #19). Wine/hosted-CI differential still unavailable (no SPs / no System32 dplayx.dll); repeat needs legacy oracle environment (P2) |
| Real-application compatibility | Unit-tested + genuine-Windows CI runtime (menu level) | Stronghold Crusader HD exercised to title/main menu on windows-latest (EV-061, EV-062); gameplay and multiplayer beyond menu entry not yet driven (EV-063) |
| Performance | Reference-tested (ours, genuine Windows) | windows-latest baselines recorded (EV-056: send_recv_small 0.61us/op, enum_players 0.32us/op, create_destroy_player 0.72us/op, send_recv_1k 1.20us/op); oracle-side perf baselines on the oracle PC in phase22 (EV-054). REQ-PERF-001/002 evidence exists; statuses remain Draft pending G-review |

Known limitations are published in DOC-020.
