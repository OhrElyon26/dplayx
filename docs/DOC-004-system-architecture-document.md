# DOC-004 System Architecture Document — DPlayX Rust

Document ID: DPLAYX-SDLC-001 / DOC-004
Version: 0.1 (seed, 2026-12-12, Phase 6 in progress)
Status: Draft—Dev (2026-12-12): architecture implemented (win32-abi, dplay-types, com-runtime session/lobby, Phase 11 UDP transport); Windows referee review pending
Inputs: Blueprint §7/§8/§9, DOC-003 inventories, DOC-006 ICD, DOC-018 evidence, DOC-016 risks

## 1. Architecture principles (Blueprint §7.1)

Modular design; explicit ABI boundaries; separation of API and protocol concerns; version-specific adapters; shared internal session engine only where semantics permit; independent protocol implementations per family; explicit memory ownership (MO-01..MO-08); deterministic testing; evidence-backed compatibility decisions; minimal unsafe Rust; no application-specific core logic.

## 2. Logical architecture (Blueprint §7.2)

    Windows Applications
            |
            v
    Windows DLL Compatibility Layer      [dll/dplayx — exports, DllMain, panic containment]
            |
            v
    COM Runtime and Class Factories      [crates/com-runtime — factory, QI identity, refcounting]
            |
            v
    API Compatibility Adapters
       |            |            |
       v            v            v
    DP2/3/4       Lobby         DP8        [crates/dplay2, dplay3, dplay4, dplay-lobby, dplay8]
       |            |            |
       +------------+------------+
                    |
                    v
                Core Runtime                 [session/player/group/message/address engines]
       |            |            |
       v            v            v
    Session      Messaging    Address
    Engine       Engine       Engine
       |            |            |
       +------------+------------+
                    |
                    v
               Protocol Layer                [crates/protocol-dp4, protocol-dp8]
            |                  |
            v                  v
         DP4 Codecs         DP8 Codecs
            |                  |
            +--------+---------+
                     |
                     v
          Provider Abstraction             [crates/provider-api]
                     |
                     v
             Transport Layer               [crates/transport]
                     |
                     v
            Windows Networking (Winsock, via Rust FFI)

Shared/public types live in crates/dplay-types (GUIDs, HRESULTs, ABI structures, vtable slot constants — DOC-006). Cross-cutting diagnostics in crates/diagnostics. The Windows ABI layer is crates/win32-abi (calling conventions, structure conversion, HRESULT translation, FFI protection).

Final DLL/deployment boundaries are NOT decided by this logical diagram: they follow Phase 4 runtime-identity research (e.g. DP8's actual DLL identities, EV-012 UNKNOWN) per Blueprint §7.2 note and §3.3. dll/runtime-components/ in the §9 layout stays empty until that research closes.

## 3. Component responsibilities (Blueprint §7.3, mapped to crates)

| Component | Crate(s) | Responsibility |
|---|---|---|
| Windows ABI layer | win32-abi, dll/dplayx | Exports, calling conventions, parameter validation, structure conversion, HRESULT translation, FFI panic containment, init/shutdown |
| COM runtime | com-runtime | Class factories, interface negotiation (8-IID whitelist EV-004), object identity, refcounting (MO-02/03), registration/activation |
| API adapters DP2/3/4 | dplay2, dplay3, dplay4 | Generation-specific semantics/errors over the core engine; 53-slot 4A surface per DOC-006 §4 |
| Lobby adapter | dplay-lobby | Lobby COM interfaces, EnumAddress slot-5 semantics (MO-08), connection-settings flow |
| DP8 adapter | dplay8 | Separate object model (Client/Server/Peer/Address…, EV-019); no shared legacy protocol code |
| Core engines | session-engine, player-engine, group-engine, message-engine, address-engine | Sessions, players/groups, descriptions, identifiers, events, queues, lifecycle; DPADDRESS chunk production (MO-01) |
| Protocol engines | protocol-dp4, protocol-dp8 | Serialization, negotiation, discovery, sync, reliability — independent per family (REQ-PROTO-001) |
| Provider abstraction | provider-api | Enumeration, capabilities, provider addressing/discovery (REQ-NET-001: enumeration ≠ implementation) |
| Transport | transport | Socket lifecycle, send/receive, error mapping, monitored cleanup |
| Diagnostics | diagnostics | Structured logging, compat diagnostics, performance counters (no sensitive data, §12.2) |
| Shared types | dplay-types | GUID/HResult constants, ABI structures, vtable constants (generated from evidence catalogues) |

Dependency rules: dll → com-runtime/win32-abi → API adapters → core engines → protocol → provider-api → transport → diagnostics. COM/ABI layer never owns socket logic directly; protocol codecs never mutate COM objects; callbacks are never invoked while holding locks re-enterable by application calls (REQ-SEC-006, Blueprint §8.4).

## 4. Key design constraints carried into Phase 7

- Arity is architecture: every vtable slot's stack cleanup is fixed by DOC-006 §4 measurements; the ABI layer must encode signatures (not void stubs) so the compiler enforces arity.
- Ownership contracts MO-01..MO-08 (callback-catalogue) decide buffer/thread ownership per component in the Phase 7 detailed design; no component retains caller pointers beyond the call unless its contract says so with evidence.
- Threading: network/receive threads only enqueue bounded events; the application thread polls/drains (bounded per call). Exact queue bounds and cancellation semantics are Phase 7 deliverables, informed by stress tests (R-011) — no numbers are baselined here without measurement (REQ-PERF-001).
- Generations stay separate: DP4 and DP8 share only transport/diagnostics *concepts*, never protocol code or object models (R-018).

## 5. Initial threat model (seed for DOC-009, Blueprint §12)

Assets: host process memory/stability of calling applications, network peers, session integrity.
Threats: malformed packets and invalid lengths (R-017), integer overflow in length/offset arithmetic, oversized allocations, resource exhaustion (R-011), invalid identifiers, unexpected state transitions, replay/duplicates, callback reentrancy deadlocks (R-010), races/UAF/double-free from ownership mismatch (R-009), DLL search-path planting (R-016), dependency compromise (R-012), unsafe FFI defects.
Controls (summary, detail in DOC-009): untrusted-input validation everywhere at protocol/provider boundaries, checked arithmetic, explicit allocation bounds, explicit state machines, minimal reviewed unsafe blocks with safety rationale (§8.3), parser fuzzing (Phase 15), dependency pinning/audit (§14.4), artifact hashing/signing at release.

## 6. Architecture decision records (seed)

- ADR-001 (DEC-001/002/003): Blueprint approved; archives are reference-only; scope phasing DP4+Lobby first, DP8 separate later milestone.
- ADR-002 (DEC-004): Rust 1.100.1 pinned; cargo-xwin linking for Linux-host builds; native MSVC vs xwin release standardization open for DOC-013.
- ADR-003 (DEC-005/006): Wine is a development smoke environment, never a Windows referee; terminal-only execution to at most Dev until Windows evidence exists.
- ADR-004 (this slice): Interface signatures are generated from header + ret-arity evidence (DOC-006), not hand-maintained; constants in dplay-types are generated files.

## 7. Phase 6 exit path

Close G6 when: this document's component boundaries are reviewed against Phase 7 contract needs, the threat-model seed expands into DOC-009, ADR register (DOC-017) is initialized from the decision log, and open boundaries (DLL identities for DP8, provider set, queue/threading numbers) have owners and planned Phase 4/7 experiments. No component code beyond the dplay-types seed is authorized before G6/G7 per phase order.
