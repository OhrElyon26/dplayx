# DOC-005 Detailed Design Specification — DPlayX Rust

Document ID: DPLAYX-SDLC-001 / DOC-005
Version: 0.1 (seed, 2026-12-12, Phase 7 in progress)
Status: Draft—Dev (2026-12-12): FFI/session/transport contracts implemented in Phases 9–11; adapter internals deepen with Windows evidence
Inputs: DOC-003 inventories, DOC-004 architecture, DOC-006 ICD, evidence/interfaces/{method-signatures,vtable-catalogue,callback-catalogue,error-translation,hresult-catalogue}.json, Blueprint §8

## 1. win32-abi crate — FFI contracts

### 1.1 Export entry contract (every export and vtable slot)
- Signature: `unsafe extern "system" fn(this: *mut c_void, args...) -> HResult` on i686-pc-windows-msvc (`"system"` = stdcall; `this` arrives in ECX per MSVC COM convention, DOC-006 §2).
- The extern body is a thin shim: (a) validate raw pointers/sizes without dereferencing untrusted pointers first, (b) convert to safe internal calls, (c) contain panics with catch_unwind at the boundary and map any escaped panic to DPERR_EXCEPTION (0x8877005a) — a panic never unwinds across the ABI (REQ-ABI-005), (d) translate the internal result via §5 mapping. No allocation of caller-owned buffers inside the shim; ownership stays with the caller (MO-01).
- Vtable slot function types are generated from DOC-006 §4 signatures so arity is compiler-enforced: a slot declared with the wrong argument count fails to compile against the generated table shape (53 slots, SLOT_COUNT assert in dplay-types).

### 1.2 Safe memory helpers (internal contract)
- `read_u32(ptr) -> Option<u32>` / `write_u32(ptr, val)`: null-checked, and on Windows targets SEH-guarded (archive shim used __try/__except equivalents; Rust equivalent is validated before access + panic containment — exact SEH needs a Phase 9 spike, recorded as open item O-1).
- Chunk walks (DPADDRESS lists, MO-01/MO-07): offset arithmetic uses checked_add; a chunk whose header or payload would exceed the buffer rejects the whole operation (DPERR_GENERIC) — never clamp, never partially emit success.
- GUID comparison: 16-byte equality on raw components (d1/d2/d3/d4), no string normalization.

## 2. com-runtime crate — object contracts

### 2.1 DpObject lifetime (MO-02)
Process-lifetime singleton (created once via OnceLock-equivalent init, thread-safe): `Release` decrements but clamps at 1 and always returns 1 — the object is never freed, matching the observed caps-probe behavior (archive contract evidence). Allocation of a second object is a programming error caught by the Once guard, not a second bridge start (archive FIXES §4.3 InitOnce pattern adopted as design).

### 2.2 QueryInterface contract (MO-03, REQ-COM-002/003/005)
- Whitelist (8 IIDs, EV-004): IID_IUnknown, IID_IDirectPlay (5454e9a0), IID_IDirectPlay2 (2b74f7c0), IID_IDirectPlay2A (9d460580), IID_IDirectPlay3 (133efe40), IID_IDirectPlay3A (133efe41), IID_IDirectPlay4 (0ab1c530), IID_IDirectPlay4A (0ab1c531) → return the canonical object pointer (same address for every IID) after AddRef; null ppv → E_INVALIDARG (0x80070057); anything else → E_NOINTERFACE (0x80004002) with *ppv = null.
- Aggregation: non-null pUnkOuter in CreateInstance → CLASS_E_NOAGGREGATION (0x80040110) (standard COM, archive AIO §7.2).

### 2.3 Class factory and activation (REQ-COM-001/006)
- DllGetClassObject validates CLSID first: only CLSID_DirectPlay (d1eb6d20...) and CLSID_DirectPlayLobby (2fe8f810...) produce a factory; anything else → CLASS_E_CLASSNOTAVAILABLE (0x80040111) (EV-008).
- CreateInstance dispatch: DP IIDs → DpObject; lobby IIDs (IID_IDirectPlayLobby3 2db72490... family) → LobbyObject (dplay-lobby crate owns its 0–18 measured slots, EV-017 lobby catalogue; slots ≥19 stubbed E_NOTIMPL until invented).
- Registration: DllRegisterServer writes, per-user (HKCU\Software\Classes\CLSID\{CLSID}\InprocServer32 = this DLL path, ThreadingModel=Apartment) for BOTH CLSIDs; DllUnregisterServer removes both. HKCU (not HKCR) preserves the no-admin install property (SHIM_FIXES Fix 2). Registration correctness on real Windows is a Phase 9/13 test item — Wine registry results do not close it (DEC-006).

## 3. dplay4 adapter — method-family contracts

### 3.1 Size-probe family (slots 14 GetCaps, 18 GetPlayerAddress, 19 GetPlayerCaps, 21 GetPlayerName, 22 GetSessionDesc)
Uniform contract: null or undersized buffer → write required size (SEH/validation-guarded), return DPERR_BUFFERTOOSMALL (0x8877001e); sufficient buffer → fill exactly required bytes, write back actual size, S_OK. Null size pointer where the header signature requires one → DPERR_INVALIDPARAM (0x80070057) (archive FIXES §2.6 pattern). Slot 19 additionally requires caller preset *size == 40 (0x28) or rejects 0x80070057 (EV-016, oracle-observed). Slot 18 emits DPADDRESS chunks only: TotalSize → ServiceProvider (echoes the provider GUID recorded at DirectPlayCreate, defaulting per MO-01 evidence) → Modem chunk with double-NUL-terminated name; emitted total must equal the probe-reported size exactly.

### 3.2 Enumeration family (slots 10–13, 35; lobby slot 5)
Snapshot under lock, release lock, then invoke callbacks (REQ-SEC-006 — never call back under a reacquirable lock). Callback FALSE stops enumeration (MO-07). Slot 35 emits exactly Serial → Modem → TCPIP, each with a non-null 80-byte blob: [TotalSize chunk: GUID+DWORD size=4 → 24 B][ServiceProvider chunk: GUID+DWORD size=16 → 36 B][20 zero bytes] (EV-006, INFERRED pending oracle reproduction). Null callback where the signature requires one → DPERR_INVALIDPARAM, never a crash.

### 3.3 Session/player/group/message families (slots 4–9, 15–17, 20, 24–34, 37–52)
Phase 7 completion derives per-method normal/error contracts from DOC-006 §4 signatures + header-documented semantics, with the session state machine of §4 as the authority for transition validity. Methods the game corpus never dispatches (15,16,17,19-as-caps-except-probe, 41,43,45,47,52 per EV-007) still must exist with correct arity and safe E_NOTIMPL/DPERR_UNSUPPORTED-class failures — existence is ABI, behavior is prioritized by dispatch evidence.

## 4. State machines

### 4.1 Object lifetime
    [Created at DirectPlayCreate / factory] -> Active
    Active --Close()--> Closed --(singleton persists; Release clamps at 1)--> Closed
    There is no terminal/Free state by design (MO-02). Reopen after Close returns the same object to Active session handling per §4.2 guards.
### 4.2 Session lifecycle (semantics per archive AIO §10 — INFERRED, oracle verification Phase 13)
    Idle --Open(CREATE)--> Hosting --ready--> Hosting
    Idle --Open(JOIN)-----> Joining --JOINED(ok)--> Joined
    Joining --JOINED(fail)/ERROR--> Idle
    Joined --SESSION_LOST--> Idle ;  Any --Close--> Closed --reopen--> Idle/Hosting
Guards: duplicate/replayed JOINED outside Joining/Joined is rejected; messages not addressed to self/broadcast are dropped (archive-proven shim guards, to be differential-tested); Player IDs allocated by free-slot scan, never size+1 (archive FIXES §2.5 lesson adopted).

### 4.3 Message pump
Network thread enqueues only (bounded queue); application thread drains via slot calls (bounded per call). Bounds (archive design values 4096 queue / 8192 inbox / 256 drain — INFERRED) are Phase 7 *defaults to validate* by Phase 15 stress tests, not baselined constants (REQ-PERF-001) until measured.

## 5. Error translation (evidence/interfaces/error-translation.json, generated from hresult-catalogue 66/66)

Internal errors are a closed Rust enum; `HResult::from` mapping is total (no panic path):

| Internal condition | HRESULT | Value |
|---|---|---|
| Success | S_OK | 0x00000000 |
| Buffer too small (size probe) | DPERR_BUFFERTOOSMALL | 0x8877001e |
| Null/invalid parameter or size pointer | DPERR_INVALIDPARAM (=E_INVALIDARG) | 0x80070057 |
| Invalid object (bad this) | DPERR_INVALIDOBJECT | 0x88770082 |
| Object uninitialized | DPERR_UNINITIALIZED | 0x88770140 |
| Bad player id | DPERR_INVALIDPLAYER | 0x88770096 |
| Out of memory | DPERR_NOMEMORY (=E_OUTOFMEMORY) | 0x8007000e |
| No connection / no messages / no sessions | DPERR_NOCONNECTION / NOMESSAGES / NOSESSIONS | 0x887700aa / 0x887700be / 0x887700dc |
| Session lost | DPERR_SESSIONLOST | 0x88770136 |
| Send too big | DPERR_SENDTOOBIG | 0x887700e6 |
| Provider unavailable | DPERR_UNAVAILABLE | 0x887700fa |
| Unsupported operation | DPERR_UNSUPPORTED (=E_NOTIMPL) | 0x80004001 |
| Generic failure | DPERR_GENERIC (=E_FAIL) | 0x80004005 |
| Contained panic / internal fault | DPERR_EXCEPTION | 0x8877005a |
| Already initialized | DPERR_ALREADYINITIALIZED | 0x88770005 |
| Async pending | DPERR_PENDING (=E_PENDING) | 0x8000000a |
| Unknown IID | DPERR_NOINTERFACE (=E_NOINTERFACE) | 0x80004002 |

Full 66-entry catalogue: evidence/interfaces/hresult-catalogue.json (58 MAKE_DPHRESULT forms + 8 COM aliases, completed 2026-12-12). Additional COM values used by §2: CLASS_E_NOAGGREGATION 0x80040110, CLASS_E_CLASSNOTAVAILABLE 0x80040111 (in dplay-types HResult constants).

## 6. Threading & reentrancy specification (seed)

- One bridge/network thread per object lifetime owns sockets (transport crate); it never calls application callbacks and never mutates COM-visible state directly — it enqueues bounded events.
- All COM entry points may be called on the application thread; internal locks are held only to snapshot/copy state (duration-bounded), released before any callback or blocking wait.
- Shutdown: Close() stops session activity and notifies the sidecar/transport (archive FIXES §2.4 lesson: Close must send bye); DLL detach does not join the receive thread under the loader lock — the object is process-lifetime immortal so detach is a no-op for thread teardown (archive FIXES B lesson adopted, to be re-verified on Windows in Phase 9).

## 7. Test design derived from this specification

T-ABI-002 signature suite (each slot called through a generated function-pointer type — arity mismatch is a compile error by construction); T-ABI-004 layout asserts (already green for 6 structs, EV-017); T-COM-001..007 per §2 contracts (QI matrix over the 8-IID whitelist + negative IIDs, CLSID validation, refcount clamp, factory dispatch DP vs lobby); T-API-013 error-path suite driven by the §5 table (every row has a producing test and a consuming assertion); differential-under-Wine comparisons labelled per DEC-006, never as Windows verification.

## 8. Open items for Phase 7 completion

O-1 SEH-equivalent strategy on Rust/MSVC x86 (spike in Phase 9). O-2 Lobby signatures detail from dplobby.h (slots ≥19 unknown). O-3 Remaining 72 structure sizes. O-4 Queue bounds measurement plan (Phase 15). O-5 DP4 native protocol design blocked on EV-011 experiments (protocol-dp4 crate stays interface-only until evidence exists). O-6 DP8 detailed design deferred to Phase 12 (EV-019 documented inventory only).
