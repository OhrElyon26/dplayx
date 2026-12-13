# DPlayX Source Bug Hunt Report

**Date:** 2026-12-13  
**Target:** `dplayx-source-debug.zip` (Rust reimplementation of DirectPlay / dplayx.dll)  
**Scope:** Static code review of extracted sources (primarily `crates/com-runtime`, `dll/dplayx`, `crates/win32-abi`, `crates/dplay-types`, transport, lobby, and evidence tests). No build or dynamic execution performed.

## Executive Summary

This is a mature, heavily instrumented compatibility layer for legacy DirectPlay 2/3/4 + Lobby, aimed at games such as Stronghold Crusader. The codebase shows extensive prior bug-hunting: dozens of comments reference EV-xxx evidence items, BUG-xx / B-xx fixes, and oracle (Microsoft / Wine) differential observations. Panic containment via `catch_ffi`, careful null/size checking, session state rollbacks, and queue bounds (EV-055) are present.

**No critical memory-safety or ABI-crashing defects** were identified that are not already mitigated. Remaining issues are mostly residual style/robustness concerns, inferred constants, architectural incompleteness, and a few lifetime / protocol edge cases worth hardening.

## Architecture Notes

- Workspace with many crates (`address-engine`, `group-engine`, `message-engine`, `player-engine`, `session-engine`, `protocol-dp4/8`, `provider-api`, `transport`, `diagnostics`, `dplay2/3/4/8`, `dplay-lobby`).
- **Most of these are still cargo-new stubs** (`pub fn add(left: u64, right: u64) -> u64`). Real logic lives almost entirely inside `com-runtime` (especially the 5.5 kLOC `session.rs` + `transport.rs` + vtables).
- The modular design is aspirational; current implementation is a monolithic COM object + local UDP “DPX1” transport.
- DLL surface (`dll/dplayx`) exports the classic ordinals with a post-link ordinal rewriter (`scripts/build/fix-export-ordinals.rs`) to match the Microsoft oracle order.
- Edition 2024 + pinned toolchain `1.100.1` + static CRT for `i686-pc-windows-msvc`.

## Already-Addressed Issues (from comments)

The source itself documents a large prior hunt. Notable fixed items include:

| ID | Area | Summary of fix |
|----|------|----------------|
| EV-042 / BUG-05 | CreateInstance / DirectPlayCreate / LobbyCreate | Aggregation rejected with `CLASS_E_NOAGGREGATION` |
| EV-047 / BUG-06 | DllCanUnloadNow | Now refcount + session + transport aware (was hardcoded S_FALSE) |
| EV-043 / BUG-02 | Enumerate callbacks | Parameter typed as `Option<fn>` so NULL is detectable (plain fn pointer was non-nullable) |
| B-12.1 | DirectPlayCreate | Returns a counted reference |
| B-06 | QI identity | Unicode vs ANSI vtable pointer distinction (EV-053) |
| EV-055 | Message queue | Hard caps (65535 msgs / 64 MiB) + O(1) byte accounting |
| EV-046 | Send size | DPX1 datagram limit enforced → `DPERR_SENDTOOBIG` |
| EV-039 / EV-040 | Destroy / Join rollback | Peer maps cleared; session + transport state rolled back on failure |
| B-03 / B-04 | Player IDs & Open flags | Host-reserved ID 1, exact JOIN/CREATE mutual exclusion, DPSESSION_* vs DPOPEN_* |
| B-16 | JOIN_REJECT | Password / no-new-players reasons |
| B-28 | Transport | Stale sockets, rate limiting, generation counters, timeout restoration |
| EV-034 / REQ-ABI-005 | All vtable slots | Wrapped in `catch_ffi` so panics become `DPERR_EXCEPTION` instead of process abort |
| Many others | Caps, EnumPlayers flags, name updates, group membership scrubbing, etc. | See inline comments |

## Remaining / Potential Issues

### 1. Production `.unwrap()` / `.expect()` after invariant checks (Robustness)

Several sites check `contains_key` then immediately `get_mut(...).unwrap()` (or equivalent `expect`):

- `session.rs` ~1317, 1344 – `AddPlayerToGroup` / `DeletePlayerFromGroup`
- `session.rs` ~2267, 2293 – group parent / owner mutation
- `session.rs` ~1965 – `queue.remove(pos).expect("position found above")`
- `transport.rs` ~1105 – `g.socket.as_ref().unwrap()` after ensuring the socket exists

Under the current single mutex these are safe. If the code is later refactored (or a poison recovery path leaves state inconsistent) they become panics that `catch_ffi` turns into generic `DPERR_EXCEPTION`. Prefer `if let Some(g) = s.groups.get_mut(...)` style to keep the error path explicit and avoid any panic surface.

**Severity:** Low (contained).  
**Recommendation:** Replace with pattern-matching for clarity and future-proofing.

### 2. Inferred HRESULT – `DPERR_QUEUEFULL`

```rust
/// INFERRED (dplay.h DPERR_QUEUEFULL; not in the EV-002 measured
/// catalogue — oracle queue-full return still to be probed).
pub const DPERR_QUEUEFULL: HResult = HResult(0x88770162);
```

The value is guessed. Real Microsoft DirectPlay behaviour under queue pressure is still unconfirmed by the evidence catalogues. A wrong constant can cause games that check specific HRESULTs to misbehave.

**Severity:** Medium (compatibility).  
**Recommendation:** Measure against the oracle and update (or document the COMPATIBILITY-DECISION).

### 3. JOIN packet hard-codes name `"Guest"`

In `transport::join_host`:

```rust
sock.send_to(&encode_join_pw(b"Guest", &join_pw), host_addr)
```

The real player name is sent later via `announce_name` / `T_NAME_UPDATE`. Comments acknowledge a prior “local name lost on join” bug that this two-step process mitigates. If a host or intermediate observer only sees the JOIN packet, the name is wrong until the update arrives (or if the update is lost).

**Severity:** Low–Medium (depends on game / host expectations).  
**Recommendation:** Consider carrying the intended name in the JOIN payload itself (protocol extension) or documenting the race window.

### 4. Callback string lifetime contract

Enumeration callbacks (`EnumPlayers`, `EnumConnections`, `EnumSessions`, etc.) construct a stack-local `CString` / `DpName` whose pointers are passed to the application callback:

```rust
let cname = CString::new(...).unwrap_or_else(...);
let dpname = DpName { short_name: cname.as_ptr() as *mut u8, ... };
let cont = unsafe { cb(..., &dpname, ...) };
```

This is the classic DirectPlay contract (“strings valid only for the duration of the callback”). Games that stash the pointer and use it later will see use-after-free. Most titles obey the contract; any that do not will crash or see garbage under this implementation the same way they would under a strict Microsoft runtime.

**Severity:** Low (ABI contract).  
**Recommendation:** Keep as-is; optionally add a debug-mode copy-out or longer-lived arena if a specific title is known to violate the rule.

### 5. Architectural incompleteness

- 15+ crates remain empty stubs. Session, player, group, message and protocol logic are all inside `com-runtime::session` / `transport`.
- Custom “DPX1” UDP protocol is intentionally **not** wire-compatible with Microsoft’s SP (documented). Interoperability with real DirectPlay hosts/clients is impossible by design.
- Lobby object is minimal (only QI/AddRef/Release + EnumAddress real; other slots return `E_NOTIMPL`).

These are not runtime bugs for the intended use case (local / same-DLL multiplayer for supported games), but they limit the project’s long-term modularity and any future “talk to real DPlay” goals.

**Severity:** Design / maintenance.  
**Recommendation:** Either implement the engine crates or collapse the workspace to reduce confusion.

### 6. Minor / style observations

- A few `CString::new(static_str).unwrap()` on known-good literals (safe).
- `queued_bytes` accounting is careful; subtraction after `remove` cannot underflow under normal paths.
- `next_msg_id` uses wrapping and skips 0 (good).
- Wide ↔ ANSI conversion helpers exist and appear to bound reads; no obvious overflow.
- Static `gdwDPlaySPRefCount` export is present (ordinal 11).
- Registry self-registration uses HKCU and has rollback on partial failure (B-26).

## Positive Observations

- Extremely thorough null / size / state validation on the public ABI surface.
- Consistent panic containment on every vtable and export entry point.
- Explicit session-state machine with rollback on transport failure.
- Message queue bounded both by count and by bytes.
- Differential evidence (EV-xxx) and field-report references are dense and useful.
- Build tooling (ordinal fix-up, static CRT, Windows-native CI) is production-oriented.

## Suggested Next Steps

1. Replace remaining production unwrap/expect with explicit matching.
2. Measure the real `DPERR_QUEUEFULL` value against Microsoft `dplayx.dll`.
3. Consider embedding the intended player name in the JOIN packet.
4. Decide whether the stub crates will be filled or the workspace pruned.
5. Run the existing Windows-native smoke / net / Wine tests (workflow already present) against the current tree and capture any new FAIL lines.
6. If a specific title still misbehaves, instrument the remaining high-traffic slots (Send/Receive, CreatePlayer, Enum*) with more differential logging.

## Files Reviewed (primary)

- `dll/dplayx/src/lib.rs`
- `crates/com-runtime/src/{lib,session,transport,lobby,vtable4a,vtable4w}.rs`
- `crates/win32-abi/src/lib.rs`
- `crates/dplay-types/src/{lib,guids,hresults,vtable}.rs`
- `scripts/build/fix-export-ordinals.rs`
- Evidence harnesses under `evidence/tests/`
- Workspace / toolchain / CI configuration

---

*Report generated by static analysis of the supplied debug source tree. Dynamic reproduction or oracle differential runs were not performed in this pass.*
