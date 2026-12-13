# DOC-012 Requirements Traceability Matrix — DPlayX Rust

Document ID: DPLAYX-SDLC-001 / DOC-012
Version: 0.1 (seeded at G1/G2 draft)
Model (§16.1): Objective -> Requirement -> Evidence/Specification -> Architecture component -> Detailed design -> Implementation -> Test case -> Test result -> Release feature
Register fields (§16.2): Requirement ID, text (DOC-002), Evidence ID (DOC-018), Specification ID, Component ID, Design ID, Code reference, Test ID, Test result, Release, Status.
Rules (§16.3): no untracked requirement, no undocumented exception, no release feature without acceptance evidence, no unresolved requirement silently marked complete. This matrix therefore starts with every test result = Not run and status = Draft until G2 baselines it.

Dev freeze (DEC-008, 2026-12-13): version **0.0.1-dev** frozen at the fully green genuine-Windows CI run (EV-056, run 49004726291; re-confirmed 49071375102). Where a row's Result says "Windows pending", the windows-latest suite (winetest FAILS=0, nettest ping/pong, register/unregister, perf) now supplies genuine-Windows evidence for that surface — read those entries with EV-056..060. Rows remain **Draft—partial**: formal closure still requires G-review sign-off (§16.3 rule preserved, nothing silently marked complete). Explicitly still open: REQ-F-010 reliability (not implemented), REQ-F-003 DP8 (out of scope, DEC-007), clean-machine COM activation (OPS rows, EV-038 runner limitation), oracle-differential-only semantics (DOC-020).

| Req ID | Evidence | Component (Blueprint §9 crate) | Planned test | Result | Status |
|---|---|---|---|---|---|
| REQ-F-001 | EV-002, EV-007 (candidate; EV-022..025) | dplay2, dplay3, dplay4 | T-API-001 inventory conformance | Wine smoke PASS partial — DP4A vtable complete (EV-025); DP2/3 QI-gated only; windows-latest CI PASS (EV-056) | Draft—partial |
| REQ-F-002 | EV-007 (candidate; EV-023) | dplay-lobby | T-API-002 lobby conformance | Wine smoke PASS partial — lobby QI+EnumAddress, CreateInstance succeeds (EV-023); windows-latest CI PASS (EV-056) | Draft—partial |
| REQ-F-003 | EV-012 UNKNOWN | dplay8, protocol-dp8 | T-API-003 DP8 conformance | Out of scope (DEC-007) — DP8 declared Unsupported in DOC-019; inventory only | Draft—out of scope |
| REQ-F-004 | EV-009 (candidate; EV-023, EV-025) | session-engine | T-API-004 session lifecycle | Wine smoke PASS partial — local session lifecycle (EV-023/025) | Draft—partial |
| REQ-F-005 | EV-006, EV-007; EV-023, EV-024, EV-026) | session-engine | T-API-005 enumeration | Wine smoke PASS partial — EnumPlayers/EnumGroups/EnumSessions local+discovery (EV-023..026) | Draft—partial |
| REQ-F-006 | EV-007 (candidate; EV-023, EV-026) | session-engine, transport | T-API-006 host/join flows | Wine smoke PASS partial — local Open + UDP join two-process (EV-023, EV-026) | Draft—partial |
| REQ-F-007 | EV-009 (candidate; EV-023, EV-024) | player-engine | T-API-007 player lifecycle | Wine smoke PASS partial — player lifecycle (EV-023/024) | Draft—partial |
| REQ-F-008 | EV-024, EV-025 | group-engine | T-API-008 group operations | Wine smoke PASS partial — group operations (EV-024/025) | Draft—partial |
| REQ-F-009 | EV-003; EV-024, EV-026) | message-engine | T-API-009 send/receive semantics | Wine smoke PASS partial — Send/Receive FIFO + UDP MSG (EV-024, EV-026) | Draft—partial |
| REQ-F-010 | EV-011 UNKNOWN; EV-026) | message-engine, protocol-dp4 | T-PROTO-006 reliable/unreliable delivery | Wine two-process PASS partial — unreliable UDP only; reliability not implemented (EV-026) | Draft—partial |
| REQ-F-011 | EV-003, EV-006, EV-013; EV-022, EV-023) | address-engine, provider-api | T-API-011 address/provider enumeration | Wine smoke PASS partial — addresses/connections enumeration (EV-022, EV-023) | Draft—partial |
| REQ-F-012 | EV-009 (candidate; EV-023..025) | message-engine, com-runtime | T-API-012 async/callbacks | Wine smoke PASS partial — synchronous callbacks exercised (EV-023..025) | Draft—partial |
| REQ-F-013 | EV-003, EV-008; EV-024..026) | com-runtime (HRESULT translation) | T-API-013 error-path conformance | Wine smoke PASS partial — messaging semantics (EV-024..026) | Draft—partial |
| REQ-ABI-001 | EV-001, EV-005, EV-022 | dll/dplayx, win32-abi | T-ABI-001 PE/exports verification | Wine smoke 2026-12-12 PASS (load/create/exports, oracle ordinals); windows-latest CI PASS (EV-056); oracle referee pending | Draft — partial |
| REQ-ABI-002 | EV-002, EV-005; EV-022..025) | win32-abi | T-ABI-002 signature/calling-convention suite | Partial — Wine-tested (EV-022..025); windows-latest CI PASS (EV-056); oracle referee pending | Draft—partial |
| REQ-ABI-003 | EV-002, EV-004; EV-022..025) | win32-abi, com-runtime | T-ABI-003 IID/vtable order suite | Partial — Wine-tested (EV-022..025); windows-latest CI PASS (EV-056); oracle referee pending | Draft—partial |
| REQ-ABI-004 | EV-002, EV-003, EV-004; EV-022..025) | dplay-types, win32-abi | T-ABI-004 structure layout suite | Partial — Wine-tested (EV-022..025); windows-latest CI PASS (EV-056); oracle referee pending | Draft—partial |
| REQ-ABI-005 | EV-022..025 | win32-abi (FFI panic containment) | T-ABI-005 panic-boundary tests | Partial — Wine-tested (EV-022..025); windows-latest CI PASS (EV-056); oracle referee pending | Draft—partial |
| REQ-ABI-006 | EV-022..025 | win32-abi, com-runtime | T-ABI-006 ownership/release tests | Partial — Wine-tested (EV-022..025); windows-latest CI PASS (EV-056); oracle referee pending | Draft—partial |
| REQ-COM-001 | EV-001, EV-008; EV-022..025) | com-runtime | T-COM-001 class factory suite | Partial — Wine smoke PASS (EV-022..025); windows-latest CI PASS (EV-056) | Draft—partial |
| REQ-COM-002 | EV-004, EV-022 | com-runtime | T-COM-002 IUnknown suite | Wine smoke 2026-12-12 PASS (QI/AddRef/Release); windows-latest CI PASS (EV-056); oracle referee pending | Draft — partial |
| REQ-COM-003 | EV-004, EV-008, EV-022 | com-runtime | T-COM-003 QueryInterface differential suite | Wine smoke 2026-12-12 PASS (4/4A identity, bogus E_NOINTERFACE); differential vs oracle on Windows pending | Draft — partial |
| REQ-COM-004 | EV-022..025 | com-runtime | T-COM-004 refcount/lifetime suite | Partial — Wine smoke PASS (EV-022..025); windows-latest CI PASS (EV-056) | Draft—partial |
| REQ-COM-005 | EV-004; EV-022..025) | com-runtime | T-COM-005 identity suite | Partial — Wine smoke PASS (EV-022..025); windows-latest CI PASS (EV-056) | Draft—partial |
| REQ-COM-006 | EV-008 (negative; EV-022..025) | com-runtime, dll/dplayx | T-COM-006 activation/registration suite (Windows env) | Partial — Wine smoke PASS (EV-022..025); windows-latest CI PASS (EV-056) | Draft—partial |
| REQ-COM-007 | EV-022..025 | com-runtime, message-engine | T-COM-007 callback lifetime tests | Partial — Wine smoke PASS (EV-022..025); windows-latest CI PASS (EV-056) | Draft—partial |
| REQ-PROTO-001 | EV-010 (negative), EV-011 UNKNOWN; EV-026) | protocol-dp4, protocol-dp8 | T-PROTO-001 spec review | Partial — DPX1 Dev wire (COMPATIBILITY-DECISION, EV-026); native format UNKNOWN | Draft—partial |
| REQ-PROTO-002 | EV-011 UNKNOWN; EV-026) | protocol-dp4, protocol-dp8 | T-PROTO-002 test-vector suite | Partial — DPX1 Dev wire (COMPATIBILITY-DECISION, EV-026); native format UNKNOWN | Draft—partial |
| REQ-PROTO-003 | EV-011 UNKNOWN; EV-026) | protocol-dp4, protocol-dp8, transport | T-PROTO-003 malformed-input suite | Partial — DPX1 Dev wire (COMPATIBILITY-DECISION, EV-026); native format UNKNOWN | Draft—partial |
| REQ-PROTO-004 | EV-011 UNKNOWN; EV-026) | session-engine, protocol-dp4/dp8 | T-PROTO-004 state-transition suite | Partial — DPX1 Dev wire (COMPATIBILITY-DECISION, EV-026); native format UNKNOWN | Draft—partial |
| REQ-PROTO-005 | EV-011 UNKNOWN; EV-026) | protocol-dp4, protocol-dp8 | T-PROTO-005 negotiation tests | Partial — DPX1 Dev wire (COMPATIBILITY-DECISION, EV-026); native format UNKNOWN | Draft—partial |
| REQ-PROTO-006 | EV-011 UNKNOWN; EV-026) | protocol-dp4 | T-PROTO-006 differential reliability tests | Partial — DPX1 Dev wire (COMPATIBILITY-DECISION, EV-026); native format UNKNOWN | Draft—partial |
| REQ-SEC-001 | — | transport, protocol engines | T-SEC-001 hostile-input review/tests | Host tests PASS — hostile packet handling, mutation fuzz, truncation sweep (EV-037) | Draft—partial |
| REQ-SEC-002 | — | protocol-dp4, protocol-dp8 | T-SEC-002 bounds validation tests | Host tests PASS — codec bounds, copy_in cap, read_cstr bound (EV-030/037) | Draft—partial |
| REQ-SEC-003 | — | transport, message-engine | T-SEC-003 allocation-limit tests | Host tests PASS — 16 MiB copy_in cap at unit+slot level (EV-030/037) | Draft—partial |
| REQ-SEC-004 | — | protocol engines, address-engine | T-SEC-004 checked-arithmetic tests | Host tests PASS — checked arithmetic audits (EV-030/033/035/037) | Draft—partial |
| REQ-SEC-005 | — | protocol engines | T-SEC-005 fuzzing (Phase 15) | Deterministic mutation fuzz in CI PASS (EV-037); formal cargo-fuzz not adopted | Draft—partial |
| REQ-SEC-006 | — | com-runtime, message-engine | T-SEC-006 callback reentrancy tests | Host test PASS — enum_callback_may_reenter_slots (EV-037) | Draft—partial |
| REQ-SEC-007 | EV-009 (candidate defects) | diagnostics (defect register) | T-SEC-007 severity-process review (§12.3) | Severity review recorded in phase17 evidence (EV-037) | Draft—partial |
| REQ-NF-001 | — | workspace (all crates) | T-OPS-001 toolchain/build audit | Audit PASS — rustc/cargo 1.100.1 pinned in rust-toolchain.toml (EV-037) | Draft—partial |
| REQ-NF-002 | EV-001 | dll/dplayx (x86 target) | T-ABI-001 architecture verification | PASS — PE32 i386 verified by file/readobj on all builds (EV-037) | Draft—partial |
| REQ-NF-003 | — | scripts/build, CI | T-OPS-003 clean-build reproducibility | Partial — clean-copy build from tracked files PASS; byte-identical NO (PE timestamp/PDB GUID) (EV-037) | Draft—partial |
| REQ-NF-004 | — | diagnostics | T-OPS-004 logging review | PASS — zero logging calls in production src; no diagnostics facade by design (EV-037) | Draft—partial |
| REQ-NF-005 | — | workspace structure (§9) | T-OPS-005 architecture conformance review | PASS — 18 crates per blueprint §9; zero C/C++/Python tracked files (EV-037) | Draft—partial |
| REQ-NF-006 | — | tests/ (all suites) | T-OPS-006 deterministic-run check | PASS — repeated workspace test runs stable (EV-034/037) | Draft—partial |
| REQ-NF-007 | EV-006..EV-013 | DOC-019 compatibility matrix | T-DOC-001 matrix review | DOC-019 created (EV-037); G14 matrix review pending | Draft—partial |
| REQ-NF-008 | EV-009 (candidate) | tests/ regression suites | T-TEST-008 regression suite run | PASS — cargo test + Wine smoke/nettest + CI runs recorded (EV-037) | Draft—partial |
| REQ-NET-001 (derived) | EV-013 UNKNOWN | provider-api | T-NET-001 per-provider functional evidence review | Partial — DPX1 UDP functional two-process (EV-026/035); physical modem/serial providers not implemented, documented DOC-019/020 | Draft—partial |
| REQ-NET-002 (derived) | — | DOC-019 | T-DOC-001 matrix review | DOC-019 created (EV-037); per-provider evidence review at G14 | Draft—partial |
| REQ-PERF-001 (derived) | EV-014 UNKNOWN | tests/performance | T-PERF-001 reference baseline measurements | Partial — baselines on genuine Windows (oracle PC, both DLLs, run 48984512217; phase22 table). Single machine/TCPIP/loopback | Draft—partial |
| REQ-PERF-002 (derived) | EV-014 UNKNOWN | tests/performance | T-PERF-002 performance suite | Partial — perf.exe suite in CI (windows-native + oracle jobs); ours faster on create/destroy (2.2us vs ~108ms oracle), comparable enum; oracle send_recv Receive-miss caveat recorded | Draft—partial |
| REQ-OPS-001 (derived) | — | CI/release pipeline §14 | T-OPS-001 build-record audit | PASS — toolchain/flags/artifact hashes recorded (EV-037) | Draft—partial |
| REQ-OPS-002 (derived) | — | scripts/packaging | T-OPS-002 clean-machine install/rollback test | Partial — registration lifecycle CI-verified on real Windows run 48960304983 (EV-038); COM activation still blocked by runner orphaned HKLM + non-elevated token (clean/elevated machine needed) | Draft—partial |
| REQ-DOC-001 (derived) | — | docs/ DOC-001..020 | T-DOC-002 documentation-vs-binary review (G17) | Partial — DOC-019/DOC-020 created (EV-037); full G17 docs review pending | Draft—partial |
| REQ-TEST-001 (derived) | — | tests/ abi, com, api, protocol | T-TEST-001 coverage-of-requirements audit (§11.4) | Partial — coverage audit in phase17 evidence (EV-037) | Draft—partial |
| REQ-TEST-002 (derived) | EV-002, EV-004 | tests/interoperability (differential harness) | T-TEST-002 differential test run | Partial — differential executed on genuine Windows vs Microsoft DLL (oracle PC SHA256 32C9CA06…70759, runs 48981634740/48984512217): 46/68 checks reached (oracle crashes at second in-process Open); EV-053/054 fixes + documented divergences in DOC-020/phase22 | Draft—partial |

Specification IDs (DOC-003 RE spec, DOC-006 COM/ABI ICD, DOC-007 protocol spec, DOC-008 provider spec), detailed-design IDs, code references and release fields are populated from Phase 5 onward; until then they are intentionally blank rather than invented (§16.3).
