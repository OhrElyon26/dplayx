# DOC-006 COM and ABI Interface Control Document — DPlayX Rust

Document ID: DPLAYX-SDLC-001 / DOC-006
Version: 0.1 (seed, 2026-12-12, Phase 5)
Status: Draft—Dev (2026-12-12): signatures/arity cross-verified (53/53); runtime conformance Wine-tested Phases 9–11 (65/65 smoke + two-process transport); Windows native conformance pending
Sources: evidence/interfaces/method-signatures.json (dplay.h STDMETHOD declarations), vtable-catalogue.json (native ret-arity), clsid-iid-registry.json, hresult-catalogue.json, lobby-catalogue.json, callback-catalogue.json; oracle exports EV-015

## 1. Scope

This ICD controls the legacy x86 `dplayx.dll` binary interface: exports, COM class activation, the 53-slot `IDirectPlay4A` vtable (slots 0–52), ABI-visible structures, GUIDs and HRESULTs. DirectPlay 8 is a separate subsystem under a future DOC-007 (inventory: evidence/interfaces/dp8-inventory.json). Lobby specifics are summarized in §6.

## 2. Calling convention and ABI rules (REQ-ABI-001..006, REQ-COM-001..007)

- Architecture/convention: PE32 x86, MSVC COM convention — `this` passed in ECX, remaining arguments on the stack, callee cleans the stack (`ret N`, N = 4 * (nargs + 1) counting `this`). Callbacks use the `CALLBACK` (stdcall) convention per callback-catalogue signatures.
- Every vtable slot offset and `ret N` in §4 is measured ground truth from the native binary (vtable-catalogue). An implementation slot whose stack cleanup differs leaks bytes into `/GS`-protected caller frames and presents as a game crash — arity is release-blocking (Gate G9).
- Rust panics must never unwind across the ABI boundary (REQ-ABI-005): all extern entry points contain panics at the FFI edge (Phase 9 implementation rule, §8.2 of Blueprint).
- Buffer ownership follows callback-catalogue MO-01..MO-08. In particular: slot 18 is a size-probe-then-fill buffer contract (DPADDRESS chunks, 105 bytes in the observed configuration, caller-allocated and caller-freed); slot 19 owns the 40-byte DPCAPS contract (EV-016) — the two must never be merged.
- QueryInterface: accept IID_IUnknown, IID_IDirectPlay, IDirectPlay2/2A, IDirectPlay3/3A, IDirectPlay4, IDirectPlay4A (8-IID oracle whitelist, EV-004); return the same object identity with AddRef; otherwise E_NOINTERFACE (0x80004002).

## 3. Export surface (ordinal = name)

| Ordinal | Export | Notes |
|---|---|---|
| 1 | DirectPlayCreate | Only export imported by the target games (EV-007); returns object via out-param, E_POINTER on null out (archive AIO §4) |
| 2 | DirectPlayEnumerateA |  |
| 3 | DirectPlayEnumerateW |  |
| 4 | DirectPlayLobbyCreateA | Archive shim returns DPERR_UNSUPPORTED — oracle behavior to verify Phase 9 |
| 5 | DirectPlayLobbyCreateW | as above |
| 6 | DllCanUnloadNow |  |
| 7 | DllGetClassObject | Class factory; validates CLSID (EV-008) |
| 8 | DllRegisterServer | Registration behavior REQ-COM-006 — oracle behavior to verify Phase 9 |
| 9 | DirectPlayEnumerate |  |
| 10 | DllUnregisterServer |  |
| 11 | gdwDPlaySPRefCount | Data export |

Source: EV-015 (REA inspect-native-exports on oracle fb780f60...). Ordering above follows the verified exports table, not alphabetical order.

## 4. IDirectPlay4A vtable — 53 slots

Signature selection: among dplay.h declarations across interface versions, the variant whose argument count equals the ret-implied arity (highest line number = IDirectPlay4A block). Result: 53/53 matched, 0 mismatches — see method-signatures.json. Source-table nargs typos at slots 26/36 are resolved (both 5 args).

| Slot | Offset | Method | nargs | ret N | Signature (THIS_ = this) |
|---|---|---|---|---|---|
| 0 | 0x00 | QueryInterface | 2 | 0x0C | `QueryInterface(THIS_ REFIID riid, void** ppvObject)` |
| 1 | 0x04 | AddRef | 0 | 0x04 | `AddRef(THIS)` |
| 2 | 0x08 | Release | 0 | 0x04 | `Release(THIS)` |
| 3 | 0x0C | AddPlayerToGroup | 2 | 0x0C | `AddPlayerToGroup(THIS_ DPID idGroup, DPID idPlayer)` |
| 4 | 0x10 | Close | 0 | 0x04 | `Close(THIS)` |
| 5 | 0x14 | CreateGroup | 5 | 0x18 | `CreateGroup(THIS_ LPDPID lpidGroup, LPDPNAME lpGroupName, LPVOID lpData, DWORD dwDataSize, DWORD dwFlags)` |
| 6 | 0x18 | CreatePlayer | 6 | 0x1C | `CreatePlayer(THIS_ LPDPID lpidPlayer, LPDPNAME lpPlayerName, HANDLE hEvent, LPVOID lpData, DWORD dwDataSize, DWORD dwFlags)` |
| 7 | 0x1C | DeletePlayerFromGroup | 2 | 0x0C | `DeletePlayerFromGroup(THIS_ DPID idGroup, DPID idPlayer)` |
| 8 | 0x20 | DestroyGroup | 1 | 0x08 | `DestroyGroup(THIS_ DPID idGroup)` |
| 9 | 0x24 | DestroyPlayer | 1 | 0x08 | `DestroyPlayer(THIS_ DPID idPlayer)` |
| 10 | 0x28 | EnumGroupPlayers | 5 | 0x18 | `EnumGroupPlayers(THIS_ DPID idGroup, LPGUID lpguidInstance, LPDPENUMPLAYERSCALLBACK2 lpEnumPlayersCallback2, LPVOID lpContext, DWORD dwFlags)` |
| 11 | 0x2C | EnumGroups | 4 | 0x14 | `EnumGroups(THIS_ LPGUID lpguidInstance, LPDPENUMPLAYERSCALLBACK2 lpEnumPlayersCallback2, LPVOID lpContext, DWORD dwFlags)` |
| 12 | 0x30 | EnumPlayers | 4 | 0x14 | `EnumPlayers(THIS_ LPGUID lpguidInstance, LPDPENUMPLAYERSCALLBACK2 lpEnumPlayersCallback2, LPVOID lpContext, DWORD dwFlags)` |
| 13 | 0x34 | EnumSessions | 5 | 0x18 | `EnumSessions(THIS_ LPDPSESSIONDESC2 lpsd, DWORD dwTimeout, LPDPENUMSESSIONSCALLBACK2 lpEnumSessionsCallback2, LPVOID lpContext, DWORD dwFlags)` |
| 14 | 0x38 | GetCaps | 2 | 0x0C | `GetCaps(THIS_ LPDPCAPS lpDPCaps, DWORD dwFlags)` |
| 15 | 0x3C | GetGroupData | 4 | 0x14 | `GetGroupData(THIS_ DPID idGroup, LPVOID lpData, LPDWORD lpdwDataSize, DWORD dwFlags)` |
| 16 | 0x40 | GetGroupName | 3 | 0x10 | `GetGroupName(THIS_ DPID idGroup, LPVOID lpData, LPDWORD lpdwDataSize)` |
| 17 | 0x44 | GetMessageCount | 2 | 0x0C | `GetMessageCount(THIS_ DPID idPlayer, LPDWORD lpdwCount)` |
| 18 | 0x48 | GetPlayerAddress | 3 | 0x10 | `GetPlayerAddress(THIS_ DPID idPlayer, LPVOID lpData, LPDWORD lpdwDataSize)` |
| 19 | 0x4C | GetPlayerCaps | 3 | 0x10 | `GetPlayerCaps(THIS_ DPID idPlayer, LPDPCAPS lpPlayerCaps, DWORD dwFlags)` |
| 20 | 0x50 | GetPlayerData | 4 | 0x14 | `GetPlayerData(THIS_ DPID idPlayer, LPVOID lpData, LPDWORD lpdwDataSize, DWORD dwFlags)` |
| 21 | 0x54 | GetPlayerName | 3 | 0x10 | `GetPlayerName(THIS_ DPID idPlayer, LPVOID lpData, LPDWORD lpdwDataSize)` |
| 22 | 0x58 | GetSessionDesc | 2 | 0x0C | `GetSessionDesc(THIS_ LPVOID lpData, LPDWORD lpdwDataSize)` |
| 23 | 0x5C | Initialize | 1 | 0x08 | `Initialize(THIS_ LPGUID lpGUID)` |
| 24 | 0x60 | Open | 2 | 0x0C | `Open(THIS_ LPDPSESSIONDESC2 lpsd, DWORD dwFlags)` |
| 25 | 0x64 | Receive | 5 | 0x18 | `Receive(THIS_ LPDPID lpidFrom, LPDPID lpidTo, DWORD dwFlags, LPVOID lpData, LPDWORD lpdwDataSize)` |
| 26 | 0x68 | Send | 5 | 0x18 | `Send(THIS_ DPID idFrom, DPID idTo, DWORD dwFlags, LPVOID lpData, DWORD dwDataSize)` |
| 27 | 0x6C | SetGroupData | 4 | 0x14 | `SetGroupData(THIS_ DPID idGroup, LPVOID lpData, DWORD dwDataSize, DWORD dwFlags)` |
| 28 | 0x70 | SetGroupName | 3 | 0x10 | `SetGroupName(THIS_ DPID idGroup, LPDPNAME lpGroupName, DWORD dwFlags)` |
| 29 | 0x74 | SetPlayerData | 4 | 0x14 | `SetPlayerData(THIS_ DPID idPlayer, LPVOID lpData, DWORD dwDataSize, DWORD dwFlags)` |
| 30 | 0x78 | SetPlayerName | 3 | 0x10 | `SetPlayerName(THIS_ DPID idPlayer, LPDPNAME lpPlayerName, DWORD dwFlags)` |
| 31 | 0x7C | SetSessionDesc | 2 | 0x0C | `SetSessionDesc(THIS_ LPDPSESSIONDESC2 lpSessDesc, DWORD dwFlags)` |
| 32 | 0x80 | AddGroupToGroup | 2 | 0x0C | `AddGroupToGroup(THIS_ DPID idParentGroup, DPID idGroup)` |
| 33 | 0x84 | CreateGroupInGroup | 6 | 0x1C | `CreateGroupInGroup(THIS_ DPID idParentGroup, LPDPID lpidGroup, LPDPNAME lpGroupName, LPVOID lpData, DWORD dwDataSize, DWORD dwFlags)` |
| 34 | 0x88 | DeleteGroupFromGroup | 2 | 0x0C | `DeleteGroupFromGroup(THIS_ DPID idParentGroup, DPID idGroup)` |
| 35 | 0x8C | EnumConnections | 4 | 0x14 | `EnumConnections(THIS_ LPCGUID lpguidApplication, LPDPENUMCONNECTIONSCALLBACK lpEnumCallback, LPVOID lpContext, DWORD dwFlags)` |
| 36 | 0x90 | EnumGroupsInGroup | 5 | 0x18 | `EnumGroupsInGroup(THIS_ DPID idGroup, LPGUID lpguidInstance, LPDPENUMPLAYERSCALLBACK2 lpEnumCallback, LPVOID lpContext, DWORD dwFlags)` |
| 37 | 0x94 | GetGroupConnectionSettings | 4 | 0x14 | `GetGroupConnectionSettings(THIS_ DWORD dwFlags, DPID idGroup, LPVOID lpData, LPDWORD lpdwDataSize)` |
| 38 | 0x98 | InitializeConnection | 2 | 0x0C | `InitializeConnection(THIS_ LPVOID lpConnection, DWORD dwFlags)` |
| 39 | 0x9C | SecureOpen | 4 | 0x14 | `SecureOpen(THIS_ LPCDPSESSIONDESC2 lpsd, DWORD dwFlags, LPCDPSECURITYDESC lpSecurity, LPCDPCREDENTIALS lpCredentials)` |
| 40 | 0xA0 | SendChatMessage | 4 | 0x14 | `SendChatMessage(THIS_ DPID idFrom, DPID idTo, DWORD dwFlags, LPDPCHAT lpChatMessage)` |
| 41 | 0xA4 | SetGroupConnectionSettings | 3 | 0x10 | `SetGroupConnectionSettings(THIS_ DWORD dwFlags, DPID idGroup, LPDPLCONNECTION lpConnection)` |
| 42 | 0xA8 | StartSession | 2 | 0x0C | `StartSession(THIS_ DWORD dwFlags, DPID idGroup)` |
| 43 | 0xAC | GetGroupFlags | 2 | 0x0C | `GetGroupFlags(THIS_ DPID idGroup, LPDWORD lpdwFlags)` |
| 44 | 0xB0 | GetGroupParent | 2 | 0x0C | `GetGroupParent(THIS_ DPID idGroup, LPDPID lpidParent)` |
| 45 | 0xB4 | GetPlayerAccount | 4 | 0x14 | `GetPlayerAccount(THIS_ DPID idPlayer, DWORD dwFlags, LPVOID lpData, LPDWORD lpdwDataSize)` |
| 46 | 0xB8 | GetPlayerFlags | 2 | 0x0C | `GetPlayerFlags(THIS_ DPID idPlayer, LPDWORD lpdwFlags)` |
| 47 | 0xBC | GetGroupOwner | 2 | 0x0C | `GetGroupOwner(THIS_ DPID , LPDPID)` |
| 48 | 0xC0 | SetGroupOwner | 2 | 0x0C | `SetGroupOwner(THIS_ DPID , DPID)` |
| 49 | 0xC4 | SendEx | 9 | 0x28 | `SendEx(THIS_ DPID , DPID , DWORD , LPVOID , DWORD , DWORD , DWORD , LPVOID , LPDWORD)` |
| 50 | 0xC8 | GetMessageQueue | 5 | 0x18 | `GetMessageQueue(THIS_ DPID , DPID , DWORD , LPDWORD , LPDWORD)` |
| 51 | 0xCC | CancelMessage | 2 | 0x0C | `CancelMessage(THIS_ DWORD , DWORD)` |
| 52 | 0xD0 | CancelPriority | 3 | 0x10 | `CancelPriority(THIS_ DWORD , DWORD , DWORD)` |

Slots 18 (GetPlayerAddress) and 35 (EnumConnections) are crash-critical for callers (EV-003, EV-006): slot 18 must emit a DPADDRESS chunk list (never DPCAPS); slot 35 must emit the three native-order providers, each with a non-null 80-byte connection blob.

## 5. ABI-visible structures

Layout-verified in crates/dplay-types (compile-time size asserts pass on i686-pc-windows-msvc, EV-017): Guid 16, DPCAPS 40, DPADDRESS 20, DPSESSIONDESC 124, DPNAME 16, DPSESSIONDESC2 80 bytes. Full field lists: structure-catalogue.json (76 names; sizes beyond these six remain TBD per REQ-ABI-004 until Phase 7 detail design).

## 6. Lobby interface (summary)

CLSID_DirectPlayLobby=2fe8f810-b2a5-11d0-a787-0000f803abfc, IID_IDirectPlayLobby3=2db72490-652c-11d1-a7a8-0000f803abfc (clsid-iid-registry). Measured slot arity for lobby slots 0–18: evidence/interfaces/lobby-catalogue.json. Slot 5 `EnumAddress(this, callback, pAddress, dwAddressSize, dwFlags)` — arg4 is a size value, never an out-pointer (MO-08). Slots ≥19 UNKNOWN. Lobby method signatures: parse dplobby.h in Phase 7 detail design.

## 7. GUIDs and HRESULTs

Normative registries: evidence/interfaces/clsid-iid-registry.json (34 GUIDs) and hresult-catalogue.json (58 DPERR codes; error values are 0x88770000 + code). Generated Rust constants: crates/dplay-types/src/{guids,hresults}.rs.

## 8. Verification status and open items

- Arity/signature consistency: VERIFIED at catalogue level (53/53, this document).
- Runtime conformance (actual calls against this ICD): NOT RUN — Phase 9 native ABI/COM test suites (T-ABI-*, T-COM-*) on a Windows environment; Wine smoke tests do not close this item (§11.2 differential testing vs original runtime).
- Export behaviors for DllRegisterServer/DllCanUnloadNow/lobby-create exports at the oracle: archive claims exist, oracle reproduction pending.
- Structure sizes beyond the six asserted in §5: TBD (Phase 7).
