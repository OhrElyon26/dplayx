# DPlayX Rust (`dplayx-0.0.1-dev`) — Bug Hunt Report

Date: 2026-12-12 · Scope: every `.rs` file in the archive (about 9,000 lines: 19 workspace crates, `dll/dplayx`, `scripts/build/fix-export-ordinals.rs`, and the five `evidence/tests/*` harnesses).

---

## 1. Summary

The code is a Rust reimplementation of Microsoft's `dplayx.dll` (DirectPlay 2/3/4 and Lobby). It is a single-singleton COM object (`com-runtime`), a UDP "DPX1" transport and a PE export-ordinal patcher. 15 of the 19 crates are empty placeholders (an `add()` function plus an `it_works` test).

**Overall state:** it compiles, `clippy --all-targets` is clean and all 61 unit tests pass. The ABI layer is carefully built (arity-correct stdcall slot types, `catch_ffi` on every entry point, bounded copies, a lock discipline of "never call back with the lock held"). A previous bug hunt on 2026-12-12 has already fixed most memory-safety and spoofing problems in the transport.

What remains is almost all semantic/behavioral. Several of these will break real DirectPlay games:

- **Everything you Send is echoed back into your own receive queue**, including messages addressed to other players.
- **The player ID a client allocates can differ from the one the host assigned.**
- **Session flags are overwritten by the `Open` flags.**
- **`InitializeConnection` rejects the very blob `EnumConnections` returns.**
- **`CancelPriority` deletes an arbitrary message.**
- **There are no DirectPlay system messages at all**, and nothing about players or groups is propagated between peers.

### Findings at a glance

| ID | Sev | Title | Verified |
|----|-----|-------|----------|
| B-01 | High | `InitializeConnection` rejects the blob `EnumConnections` hands out | Test |
| B-02 | High | `Send` loops every message back to the sender's own queue; `Receive` ignores the recipient | Test |
| B-03 | High | Client's local player ID can differ from the host-assigned ID | Test |
| B-04 | High | Session `dwFlags` replaced by the `Open`/`SetSessionDesc` call flags | Test |
| B-05 | High | No system messages; join, leave, rename, data and group state are never propagated | Code + grep |
| B-06 | High | Unicode interface (`IID_IDirectPlay4`) served by the ANSI vtable; v1 `IID_IDirectPlay` gets the v4 vtable | Test |
| B-07 | High | `Open(JOIN)` ignores the chosen session and joins the first responder | Code |
| B-08 | Med | `CancelPriority` treats `dwMinPriority` as a message ID and deletes an unrelated message | Test |
| B-09 | Med | `EnumPlayers`/`EnumGroups` report player type 0 (= group) and flags 0 | Test |
| B-10 | Med | `CreatePlayer` drops `lpData` and `hEvent` | Test |
| B-11 | Med | `EnumSessions`: `ASYNC` ignored (blocks 0.5–10 s per call), no `DPESC_TIMEDOUT` call, flag filters ignored | Code |
| B-12 | Med | `DirectPlayCreate` returns an object with no `AddRef`; `DllCanUnloadNow` can unload under a live pointer; `Release` always returns 1; one shared singleton | Code |
| B-13 | Med | `GetCaps(NULL, flags)` writes through `dwFlags` as a pointer | Code |
| B-14 | Med | Non-ASCII ANSI names are corrupted (`from_utf8_lossy`) | Test |
| B-15 | Med | `GetMessageQueue` output parameters appear swapped | Code (needs oracle) |
| B-16 | Med | Failed `Open(JOIN)` leaks transport state; wrong error codes for wrong password or full session | Code |
| B-17 | Med | No liveness or cleanup: ghost players, no notice when the host closes | Code |
| B-18 | Med | `Send` validates neither `from` nor `to`; `GUARANTEED` has no reliability layer; group sends are not fanned out | Code |
| B-19 | Med | ANNOUNCE blob forwarded to the game with unsanitised fields (`lpszPassword` pointer, `dwSize`) | Code |
| B-20 | Low | `SetGroupConnectionSettings` stores a shallow copy of `DPLCONNECTION` (dangling pointers) | Code |
| B-21 | Low | `SendChatMessage` delivers raw text, not a `DPMSG_CHAT` | Code |
| B-22 | Low | Group/player ID allocation: id-0 insert on exhaustion, O(n) scans, immediate reuse | Code |
| B-23 | Low | Struct `dwSize` not validated in `Open`/`SetSessionDesc`/`EnumSessions` template | Code |
| B-24 | Low | Stale `host_addr` leaks into a later hosting session | Code |
| B-25 | Low | 64-bit host builds corrupt `DPNAME`/session-desc layouts; misaligned casts | Code |
| B-26 | Low | `DllUnregisterServer` fails when nothing is registered; partial registration on error | Code |
| B-27 | Low | Class factory ignores which CLSID it was fetched for; lobby/DP edge cases | Code |
| B-28 | Low | Transport hygiene (busy-spin on persistent recv error, stale comment, DISCOVER amplification, plaintext password) | Code |
| B-29 | Info | Test harnesses encode some of the bugs above as "expected" | Code |
| B-30 | Info | Build/config notes | Code |

**Verified = Test** means I wrote a throwaway test against a *copy* of the code and watched it fail. The output is in Appendix A. Your source tree was not modified. **Code** means found by reading, with the reasoning shown.

**Confidence caveat.** Where I say "real DirectPlay does X", that is from my knowledge of `dplay.h`, `dplobby.h` and the DirectX 6/7 SDK docs. The project's own differential evidence ("oracle" runs against Microsoft's DLL) is not in the archive. Items where the oracle could legitimately disagree with me are marked **(verify vs oracle)**. Numeric constants I am less than certain of are marked "check the header".

---

## 2. Method and limits

- Read every source file in full.
- Built and ran on the host. The pinned toolchain `1.100.1` could not be downloaded in my sandbox (network allow-list), so I used the installed stable (rustc 1.97.0): `cargo check`, `clippy --all-targets` and `cargo test --workspace` all pass (61 tests, 0 failures).
- **Not done:** the real target (`i686-pc-windows-msvc`), the `cfg(windows)` registry code (read only), the Windows harnesses in `evidence/tests/*`, and any run against Microsoft's DLL.
- I cross-checked all 53 vtable slot arities (`ret N` byte counts) against the DirectPlay4 method signatures: all correct. All 19 lobby slots: correct. The GUID table (≈35 GUIDs) and the `DPERR_*` table were checked against the headers and look right (`DPERR_QUEUEFULL` is acknowledged as inferred).

---

## 3. Findings

File references are `path:line` in the original archive.

### B-01 — `InitializeConnection` rejects the blob `EnumConnections` hands out *(High, verified)*

**Where:** `crates/com-runtime/src/session.rs:1718-1728` (`read_blob_size`), `:1806-1819` (`initialize_connection_impl`), `:597-607` (`connection_blob`).

**What:** `read_blob_size` treats the first `u32` of the buffer as the blob's byte length and caps it at 16 MiB. That is correct for a `DPLCONNECTION` (its first field is `dwSize`). But `InitializeConnection`'s argument is the `lpConnection` blob from `EnumConnections`, which is a **DPADDRESS chunk list**. That list starts with a 16-byte GUID, and `connection_blob()` starts with `DPAID_TotalSize` (`d1 = 0x1318f560`). Read as a length: 320,009,568 bytes, which is over the cap.

**Failure:** the standard DirectPlay 3+ startup, `EnumConnections` followed by `InitializeConnection(lpConnection)`, returns `E_INVALIDARG` (0x80070057). The harness hides this because `winetest-main.rs:531-539` passes a hand-built buffer whose first dword is 128.

**Fix:** parse address-list size from the `DPAID_TotalSize` chunk for `InitializeConnection`, and keep the `dwSize` path only for `DPLCONNECTION` (`SetGroupConnectionSettings`).

```rust
/// Total size of a DPADDRESS chunk list: first chunk must be DPAID_TotalSize.
unsafe fn address_list_size(ptr: *const u8) -> Option<usize> {
    if ptr.is_null() { return None; }
    let guid = unsafe { std::slice::from_raw_parts(ptr, 16) };
    if guid != win32_abi::guid_bytes(&guids::DPAID_TotalSize) { return None; }
    let payload_len = unsafe { std::ptr::read_unaligned(ptr.add(16) as *const u32) };
    if payload_len != 4 { return None; }
    let total = unsafe { std::ptr::read_unaligned(ptr.add(20) as *const u32) } as usize;
    (24..=MAX_COPY_SIZE as usize).contains(&total).then_some(total)
}
// initialize_connection_impl: use address_list_size(conn as *const u8) instead of read_blob_size(conn)
```

Update `winetest-main.rs` to feed back the exact blob received in `enum_conn_cb`.

---

### B-02 — `Send` echoes every message into the sender's own queue; `Receive` ignores the recipient *(High, verified)*

**Where:** `session.rs:1225-1281` (`send_impl_id`), `:1403-1465` (`receive_impl`), `:1369-1388` (`get_message_count`), `:2158-2186` (`enqueue_inbound`), `transport.rs:458-459` (host enqueues every relayed MSG).

**What:** the code comment says "Unknown non-zero recipients are still queued (single-process model)". There is one FIFO per process. `send_impl_id` pushes every message into it regardless of `to`, and then also routes it to the network. `receive_impl` filters only by sender (`DPRECEIVE_FROMPLAYER`), never by recipient. `get_message_count(id)` returns the whole queue length for any player. On the host, `host_loop` also enqueues every MSG it merely *relays* between two other peers.

**Failure (test V3):**

```
Host (player 1) sends to remote player 2 -> Host's own Receive() returns that message
  (from=1, to=2, "secret-to-peer")
```

So a game's receive loop reads its own outgoing traffic. The host also sees all peer-to-peer traffic: players' private messages and its own broadcasts.

**Fix:**

1. Add `local: bool` to `PlayerInfo`. Set it `true` in `create_player`, `false` in `add_remote_player`/`insert_player_with_id`.
2. Decide at delivery time whether any local player is a recipient, and queue only then:
   - `to == 0` (ALLPLAYERS): deliver if there is at least one local player other than `from`. This is how I recall real DirectPlay behaving, since the sender does not receive its own broadcast **(verify vs oracle)**.
   - `to` is a local player id: deliver.
   - `to` is a group: deliver if the group has a local member.
   - otherwise: do not queue locally.
3. Apply the same predicate in `enqueue_inbound` so the host does not keep relayed traffic.
4. Make `Receive` honor `lpidTo`/`DPRECEIVE_TOPLAYER` and `get_message_count(id)` count only messages for `id`.

```rust
fn is_local_recipient(s: &SessionInner, from: u32, to: u32) -> bool {
    match to {
        0 => s.players.iter().any(|(id, p)| p.local && *id != from),
        id if s.players.get(&id).is_some_and(|p| p.local) => true,
        id => s.groups.get(&id).is_some_and(|g|
                g.members.iter().any(|m| s.players.get(m).is_some_and(|p| p.local))),
    }
}
```

Note: `perf-main.rs` and the `winetest` messaging checks send player→itself. Sends addressed to a local player must keep working, so do not drop messages where `from == to` and the player is local.

---

### B-03 — Client's local player ID can differ from the host-assigned ID *(High, verified)*

**Where:** `transport.rs:605-619` (`join_host` reads `ack_id` but only uses it to skip a roster row), `session.rs:260` (`create_player` calls `alloc_id()` locally), `session.rs:2188-2213` (host assigns in `add_remote_player`).

**What:** the host assigns the guest an ID at JOIN time from its table of players **and groups**. The guest never stores that ID. Its later `CreatePlayer` allocates "lowest free ID" from its own table, which has the host placeholder and roster players but no groups. The code comment ("CreatePlayer allocates that same ID locally next") assumes the two tables stay aligned.

**Failure (test V7):** the host has created one group (id 2) and a player (id 1). A guest joins, and the host's `JOIN_ACK` says id 3. The guest's `CreatePlayer` allocates id 2. Messages the guest sends carry `from=2`, but the host rewrites `from` to 3 from the sender's address. The guest's echoes use 2 and the host's relays use 3, so `idFrom` disagrees across the session.

Related: the guest hard-codes the host as player 1 (`session.rs:548-562`, `transport.rs:618`). If a JOIN arrives before the host calls `CreatePlayer`, the guest takes id 1 and the host's own player becomes 2.

**Fix:** have the guest remember the ID from the ack and have `CreatePlayer` use it for its first local player.

```rust
// SessionInner: pub assigned_player_id: Option<u32>   (reset() clears it)
// transport::join_host on success:
super::session::set_assigned_id(ack_id);

// create_player_impl, inside with_session, replacing alloc_id():
let id = match s.assigned_player_id.take() {
    Some(a) if !s.players.contains_key(&a) => a,
    _ => s.alloc_id(),
};
```

Also reserve host player id 1 at `Open(CREATE)` (or put the host's player ID in `JOIN_ACK`) so the "host is 1" assumption holds.

---

### B-04 — Session `dwFlags` replaced by the call flags *(High, verified)*

**Where:** `session.rs:411-430` (`snapshot_desc` does not return `dw_flags`), `:442-454` (`set_session_desc_impl` sets `s.flags = flags`), `:523-545` (`open_impl` sets `s.flags = flags`).

**What:** `s.flags` is meant to be `DPSESSIONDESC2.dwFlags` (`DPSESSION_*`). It is assigned the *method's* `dwFlags` argument: `DPOPEN_JOIN`/`DPOPEN_CREATE` (1 or 2) in `Open`, and the reserved `0` in `SetSessionDesc`.

**Failure (test V2):** `Open(CREATE)` with `desc.dwFlags = 0x44` (e.g. `DPSESSION_MIGRATEHOST | DPSESSION_KEEPALIVE`) stores `0x2`. `GetSessionDesc` and the DISCOVER ANNOUNCE (`current_desc_blob`) both report `0x2`. A `DPSESSION_PASSWORDREQUIRED` / `DPSESSION_NEWPLAYERSDISABLED` / `DPSESSION_CLIENTSERVER` hint set by the host is lost. A joined client's `GetSessionDesc` reports `0x1`, which is `DPSESSION_NEWPLAYERSDISABLED`.

**Fix:** return `d.dw_flags` from `snapshot_desc` and assign it. Also OR in `DPSESSION_PASSWORDREQUIRED` (check the header for the value) when a password is set, so the flag is announced.

```rust
fn snapshot_desc(desc: *const DpSessionDesc2) -> SessionSnap { /* add: flags: d.dw_flags */ }
// open_impl:       s.flags = snap.flags;   // not the DPOPEN_* argument
// set_session_desc:s.flags = snap.flags;
```

`DPOPEN_RETURNSTATUS` and a `CREATE|JOIN` combination should also be handled separately from session flags. Today `JOIN|CREATE` silently means CREATE.

---

### B-05 — No system messages; nothing about players or groups is propagated *(High, code + grep)*

**Where:** whole crate; `grep -r "DPSYS\|SYSMSG"` returns nothing. `transport.rs:406-443` (JOIN handler), `:475-506` (NAME_UPDATE/LEAVE).

**What:** real DirectPlay delivers `DPMSG_CREATEPLAYERORGROUP`, `DPMSG_DESTROYPLAYERORGROUP`, `DPMSG_SETPLAYERORGROUPNAME`, `DPMSG_SETPLAYERORGROUPDATA`, `DPMSG_SESSIONLOST`, `DPMSG_HOST` and others through `Receive` with `idFrom = DPID_SYSMSG (0)`. Most games discover other players this way. Here:

- The host never tells existing clients about a new player. A client only learns the roster at its own JOIN.
- `LEAVE` and `NAME_UPDATE` are not relayed.
- Player data, group creation and membership, and group data are local only. `SetPlayerName` is never announced; only `CreatePlayer` does that.
- The host's own app is never told a client joined.

**Failure:** client B never sees client A if A joins after B. Lobby UIs and "player joined/left" logic never fire. This is the largest functional gap.

**Fix (outline):**

1. Define the `DPMSG_*` structures in `dplay-types` (check `dplay.h` for the `DPSYS_*` values, e.g. `DPSYS_CREATEPLAYERORGROUP`, `DPSYS_DESTROYPLAYERORGROUP`, `DPSYS_SESSIONLOST`, `DPSYS_HOST`, `DPSYS_SETPLAYERORGROUPNAME`, `DPSYS_SETPLAYERORGROUPDATA`).
2. Generate them on `CreatePlayer`, `DestroyPlayer`, group operations, rename, data changes and session loss, and queue them with `from = 0`.
3. Add wire packets (`PLAYER_ADD`, `PLAYER_DEL`, `PLAYER_NAME`, `GROUP_*`) that the host fans out to all peers, so every endpoint converges on the same state.
4. Suppress them if `DPSESSION_NODATAMESSAGES`-style flags apply (check the header).

---

### B-06 — Unicode interface served by the ANSI vtable *(High, verified)*

**Where:** `com-runtime/src/lib.rs:41-53` (`qi_whitelisted`), `:199-225`, `:425-431`; `session.rs:153-183` (`read_cstr`, `name_from_dpname`); vtable type `DpVtbl4A`.

**What:** `QueryInterface`/`CreateInstance` return the same pointer and ANSI vtable for `IID_IDirectPlay4` (Unicode) and `IID_IDirectPlay4A`. For the Unicode IID, `lpszShortName`, `lpszSessionName`, `lpszPassword` and `DPCHAT.lpszMessage` are UTF-16, and callbacks and `GetPlayerName` must return UTF-16. Everything here reads and writes 8-bit strings.

`IID_IDirectPlay` (v1) is also whitelisted and answered with the v4 vtable, but the v1 interface has a different method order. The v2/v3/v4 vtables are prefixes of each other, so those are fine.

**Failure (test V8):** a Unicode caller creates a player "Alice". The library reads the UTF-16 buffer as ANSI and stores `"A"`. Session names are truncated the same way.

**Fix:**

- Add a separate `DpVtbl4W` (same 53 slots) whose string-bearing slots convert UTF-16↔internal (`CreatePlayer`, `CreateGroup(+InGroup)`, `Open`/`SecureOpen`, `SetSessionDesc`, `Set/GetPlayerName`, `Set/GetGroupName`, `GetSessionDesc`, `EnumPlayers/Groups/Sessions` callbacks, `SendChatMessage`, `EnumConnections`).
- Give each interface its own header object (the EV-053 evidence already notes that Microsoft's create pointer differs from the 4A pointer).
- Return `E_NOINTERFACE` for `IID_IDirectPlay` v1 unless a real v1 vtable is implemented.

---

### B-07 — `Open(JOIN)` ignores `lpsd->guidInstance` *(High, code)*

**Where:** `transport.rs:678-680` (`discover` records only the first responder), `:569-626` (`join_host`), `session.rs:523-575` (`open_impl`).

**What:** `discover()` stores `host_addr = first responder`. `Open(JOIN)` never looks at the instance GUID the app picked from the enumeration. With two or more sessions on the LAN, the app lists both but always joins the first one that answered. If `EnumSessions` finds nothing, a stale `host_addr` from an earlier call may be reused.

**Fix:**

```rust
// transport: keep every responder keyed by session instance GUID
static DISCOVERED: Mutex<HashMap<[u8; 16], SocketAddr>> = ...; // cleared at start of discover()
// discover(): for each valid blob -> insert(blob[8..24], addr)   // guidInstance is at offset 8
// join_host(inst: &Guid): host = DISCOVERED.get(&guid_bytes(inst)) else return Err(NoSessions)
```

`open_impl` passes `inst`, and a missing entry returns `DPERR_NOSESSIONS` instead of `DPERR_CONNECTIONLOST`.

---

### B-08 — `CancelPriority` deletes an unrelated message *(Med, verified)*

**Where:** `session.rs:2107-2122`.

**What:** the header is `CancelPriority(DWORD dwMinPriority, DWORD dwMaxPriority, DWORD dwFlags)`. The code's comment ("INFERRED first param is the message ID") is wrong. The first argument is passed to `cancel_by_id`.

**Failure (test V4):** `CancelPriority(1, 100, 0)`, a valid priority range, silently deletes the queued message with id 1. That message was received, or it was an echo of the app's own send.

`CancelMessage` has the related flaw: it removes the local copy of a message that has already gone out on the wire, and returns `S_OK`. Real DirectPlay cancels only a send that is still pending.

**Fix:** since sends are not queued, `CancelPriority` should touch no received messages. Return `S_OK` (nothing to cancel), or `DPERR_CANCELFAILED` for a specific-ID cancel of a message already sent. Fix `winetest-main.rs:566-572`, which encodes the wrong semantic.

---

### B-09 — `EnumPlayers`/`EnumGroups` callbacks get type 0 and flags 0 *(Med, verified)*

**Where:** `session.rs:354` (`cb(id, 0, &dpname, 0, ctx)`), `:1028` (`invoke_name_callbacks`).

**What:** the callback is `(DPID, DWORD dwPlayerType, LPCDPNAME, DWORD dwFlags, LPVOID)`. `DPPLAYERTYPE_GROUP` is 0 and `DPPLAYERTYPE_PLAYER` is 1. Players are reported as groups, and `dwFlags` is always 0 so apps cannot tell local from remote players (check the header for `DPPLAYER_LOCAL`).

The `lpguid` and `dwFlags` filter arguments (`DPENUMPLAYERS_LOCAL/REMOTE/GROUP/...`) are ignored, and `EnumGroups` lists nested groups as well.

**Test V5:** `EnumPlayers -> cb(id=1, type=0, flags=0)`.

**Fix:** pass `1` for players and `0` for groups, pass the stored player flags OR'd with the local flag, and apply the flag filters. This needs the `local` field from B-02.

---

### B-10 — `CreatePlayer` drops `lpData` and `hEvent` *(Med, verified)*

**Where:** `session.rs:219-285` (parameters `_event`, `_data`, `_data_size` unused).

**What:** `GetPlayerData` after `CreatePlayer(lpData=…)` returns size 0 (test V6). `hEvent` is never signalled, so any game that waits on the player's event for incoming messages never wakes.

**Fix:** copy the data with `copy_in` into `PlayerInfo.data`, store the event handle, and call `SetEvent` (kernel32) after `enqueue_inbound`/local delivery for the destination player. `DestroyPlayer` should drop the handle. The `DPNAME` long name and `dwFlags` are also dropped; store them if `GetPlayerName` needs them.

---

### B-11 — `EnumSessions` ignores flags and never sends the final callback *(Med, code)*

**Where:** `session.rs:1510-1615`, `transport.rs:630-682`.

**What:**

- `DPENUMSESSIONS_ASYNC` and `STOPASYNC` are ignored. Games poll `EnumSessions(…, ASYNC)` every frame with `dwTimeout = 0`. Here each call runs the synchronous path, and `timeout == 0` becomes **2,000 ms** (`transport.rs:631-635`), so the game freezes for 2 seconds per poll. A non-zero timeout is also clamped to the range 500 ms–10 s.
- `DPENUMSESSIONS_ALL/AVAILABLE/PASSWORDREQUIRED` are ignored. With flags 0 real DirectPlay returns only joinable sessions (not full, no password, new players enabled), and this implementation returns everything.
- The callback is never invoked with `lpThisSD == NULL, dwFlags == DPESC_TIMEDOUT`, which is how apps detect the end of enumeration.
- When the object is Hosting or Joined, `EnumSessions` returns only the local session and never discovers others.

**Fix:** implement an async mode (send DISCOVER, return immediately, collect ANNOUNCEs on later calls), apply the availability filters from `dwFlags` and the announced flags, and always finish with the `DPESC_TIMEDOUT` call.

---

### B-12 — Object lifetime and singleton problems *(Med, code)*

**Where:** `dll/dplayx/src/lib.rs:41-46` (no AddRef), `:188-189` (lobby does AddRef), `com-runtime/src/lib.rs:99-121`, `:178-195`.

**What:**

1. `DirectPlayCreate` returns the object without calling `addref_count()`. `CreateInstance`, `QI` and `DirectPlayLobbyCreate` all do. `can_unload_now()` returns true when `refcount <= 1`, so after `DirectPlayCreate` and before `Open`, `DllCanUnloadNow` says **S_OK** while the app holds a live pointer. `CoFreeUnusedLibraries` could then unload the DLL.
2. `Release` always returns 1 and never goes below 1. A `while (p->Release());` idiom spins forever. The lobby object returns real counts, so the two objects are inconsistent.
3. There is **one global `DpObject`** for every `DirectPlayCreate` call. Two objects in one process, such as one for enumerating and one for hosting, or a lobby-launched pair, share state: one `Close()` kills the other's session.
4. `object_ptr()` (`lib.rs:86`) returns a pointer to `DpObject`, which has no vtable word. It is unused today, but calling through it would crash. Remove it.

**Fix:** AddRef in `DirectPlayCreate` and `DirectPlayLobbyCreate`; give `Release` honest counts (keep the floor only if the oracle demands it, **verify vs oracle**); long-term, allocate one object per create call and keep `session`, `provider` and the queue per object. The current singleton design makes B-05/B-02 fixes harder.

---

### B-13 — `GetCaps(NULL, flags)` writes through `dwFlags` *(Med, code)*

**Where:** `com-runtime/src/lib.rs:255-267`; the test is in `winetest-main.rs:183`.

**What:** the "size-probe quirk" treats `dwFlags` as a pointer: `write_u32(flags as *mut u32, 40)`. This reproduces a probe the oracle evidence showed from one game. But any ordinary call with `lpDPCaps == NULL` and a legal flag value (`DPGETCAPS_GUARANTEED = 1`, or 0, which is null-safe) writes 4 bytes to address 1. This is an access violation, and `catch_ffi` does not catch SEH faults.

**Fix:** only treat `dwFlags` as a pointer if it looks like a user pointer and is writable. Otherwise return `DPERR_INVALIDPARAMS`.

```rust
#[cfg(windows)] unsafe extern "system" { fn IsBadWritePtr(p: *mut c_void, n: usize) -> i32; }
if caps.is_null() {
    if flags > 0xFFFF && flags % 4 == 0 && unsafe { IsBadWritePtr(flags as *mut c_void, 4) } == 0 {
        unsafe { write_u32(flags as *mut u32, 40) };
        return hresults::DPERR_BUFFERTOOSMALL.0;
    }
    return hresults::DPERR_INVALIDPARAMS.0;
}
```

The non-NULL path also does not validate `lpDPCaps->dwSize == 40` or the flags, unlike `GetPlayerCaps`.

---

### B-14 — Non-ASCII ANSI names are corrupted *(Med, verified)*

**Where:** `session.rs:153-166` (`read_cstr` uses `String::from_utf8_lossy`); every name path (player, group, session name, password, chat).

**What:** ANSI strings are in the system code page (Windows-1252 and others), not UTF-8. A byte like `0xE9` becomes U+FFFD and is lost for good. Test V8: `"Jos\xE9"` → `"Jos\u{FFFD}"`. The same text is later written back out as UTF-8 by `CString::new(...)`. Passwords also go through this, so a non-ASCII password can never match.

**Fix:** keep names and passwords as raw `Vec<u8>` (or decode with `MultiByteToWideChar(CP_ACP)` on Windows and re-encode on output). Compare passwords as bytes.

---

### B-15 — `GetMessageQueue` outputs appear swapped *(Med, verify vs oracle)*

**Where:** `session.rs:2041-2076`.

**What:** the DirectPlay4 header is `GetMessageQueue(DPID idFrom, DPID idTo, DWORD dwFlags, LPDWORD lpdwNumMsgs, LPDWORD lpdwNumBytes)`. The code writes the constant `65535` to the 4th parameter (named `out_max`) and the **message count** to the 5th. So `NumMsgs` always reads 65535 and `NumBytes` reads the message count. The test (`winetest-main.rs:561`) asserts `qmax == 65535 && qnum == 1`, which locks the behavior in.

I cannot rule out that Microsoft's runtime really returns something odd here, which is why this is a "verify" item. Also, `dwFlags` (`DPMESSAGEQUEUE_SEND` / `RECEIVE`) is ignored.

**Fix (if confirmed):**

```rust
let (msgs, bytes) = with_session(|s| s.queue.iter()
    .filter(|m| (from == 0 || m.from == from) && (to == 0 || m.to == to))
    .fold((0u32, 0u32), |(n, b), m| (n + 1, b.saturating_add(m.data.len() as u32))));
write_u32(out_msgs, msgs); write_u32(out_bytes, bytes);
```

---

### B-16 — Failed `Open(JOIN)` leaks transport state; wrong error codes *(Med, code)*

**Where:** `session.rs:576-584`, `transport.rs:569-626`, `:546-565`.

**What:**

1. When `join_host` creates its socket and then times out or is refused, the rollback does only `s.reset(Idle)`. The client socket, `host_addr` and `join_password` stay set. `transport_active()` stays true, so `DllCanUnloadNow` keeps returning S_FALSE.
2. A wrong password, or a full session (`add_remote_player` returns 0), makes the host silently drop the JOIN. The client waits the full **3 s** and then gets `DPERR_CONNECTIONLOST`. The expected codes are `DPERR_INVALIDPASSWORD`, and for a full session `DPERR_NONEWPLAYERS`/`DPERR_CANTADDPLAYER` (check which the header documents for that case).
3. Joining with no discovered host returns `DPERR_CONNECTIONLOST`; `DPERR_NOSESSIONS` is the natural code.
4. `start_host` returning false (port 47747 already bound) makes `Open(CREATE)` fail with `CONNECTIONLOST`. The comment at `transport.rs:347-348` still says "caller proceeds local-only".

**Fix:**

- Add a `JOIN_REJECT(reason)` packet.
- Make the client return the matching DPERR immediately instead of waiting out the timeout.
- Call a non-LEAVE `transport::reset()` in the rollback.
- Fix the stale comment.

---

### B-17 — No liveness or cleanup *(Med, code)*

**Where:** `transport.rs:547-565`, `session.rs:2288-2300` (`leave_id`).

**What:**

- `stop()` sends `LEAVE` only if `leave_id() != 0`. `leave_id` returns the smallest non-1 player id, which is 0 if the client opened a session but never called `CreatePlayer`. The host, however, created that client's player at JOIN time. The player is never removed.
- `leave_id`'s heuristic can also name a different client's id. This is harmless today because the host acts on the sender address, but the value is meaningless.
- A crash or kill never sends LEAVE. There is no keepalive or timeout, so ghost players occupy `dwMaxPlayers` slots forever.
- When the host calls `Close`, clients are told nothing (no session-lost). They keep sending to a dead host.

**Fix:** always send LEAVE when `Joined`; add periodic PING/PONG with a timeout that removes silent peers; send a `HOST_CLOSED` packet from `stop()` and turn it into `DPMSG_SESSIONLOST` on clients (see B-05).

---

### B-18 — `Send` validation and delivery semantics *(Med, code)*

**Where:** `session.rs:1225-1281`, `transport.rs:702-719`.

**What:**

- `from` and `to` are never checked. A bogus or non-local sender, or a nonexistent recipient, returns `S_OK`; real DirectPlay returns `DPERR_INVALIDPLAYER`.
- `to` as a **group ID** is not expanded. Remote group members receive nothing; `route_outbound` only knows player addresses. (A group send from a host drops silently because `host_addr` is `None` there.)
- `DPSEND_GUARANTEED` and ordering are not honored. DPX1 is raw UDP with no ack, retransmit or sequencing. Loss or reordering on a real network violates the guaranteed contract that games rely on.
- Messages over 65,490 bytes are rejected, but even smaller datagrams over the path MTU fragment. That is acceptable, but worth documenting.

**Fix:** validate `from` (must be a local player) and `to` (0, a player or a group); expand groups to member addresses; add a small reliability layer (sequence numbers, ACK, resend) when `DPSEND_GUARANTEED` is set.

---

### B-19 — ANNOUNCE blob forwarded to the game unsanitised *(Med, code)*

**Where:** `session.rs:1538-1550`, `transport.rs:326-328` (`valid_announce_blob`).

**What:** only length ≥ 81 and a NUL somewhere after byte 80 are checked. Bytes 0–79 (a `DPSESSIONDESC2` from an untrusted LAN sender) go straight to the game callback. The code fixes up `lpszSessionName` (offset 48) but not:

- **`lpszPassword` (offset 52)**: an attacker's pointer value that the game may dereference when it checks for a password. This is a remote crash vector.
- **`dwSize` (offset 0)**: anything, not necessarily 80.
- **`dwCurrentPlayers`/`dwMaxPlayers`** and reserved fields: unchecked.

**Fix:** sanitise before invoking the callback:

```rust
blob[0..4].copy_from_slice(&80u32.to_le_bytes()); // dwSize
blob[52..56].fill(0);                              // lpszPassword (do not expose pointers)
blob[56..60].fill(0);                              // dwReserved1
blob[60..64].fill(0);                              // dwReserved2
```

Also do not rely on a `Vec<u8>` being 4-byte aligned for the `*const DpSessionDesc2` cast (B-25).

---

### B-20 — `SetGroupConnectionSettings` stores a shallow struct *(Low, code)*

**Where:** `session.rs:1759-1794`.

**What:** it copies `dwSize` bytes of the caller's `DPLCONNECTION`, which contains pointers (`lpSessionDesc`, `lpAddress`, names). The pointers dangle once the caller frees its buffers, and `GetGroupConnectionSettings` hands them back. Real DirectPlay deep-copies into one packed buffer.

**Fix:** deep-copy the session desc, names and address into a single packed buffer and rewrite the pointers on `Get`.

---

### B-21 — `SendChatMessage` sends raw text *(Low, code)*

**Where:** `session.rs:1858-1890`.

**What:** the receiver gets the bare string (no NUL), not a `DPMSG_CHAT` (`dwType = DPSYS_CHAT`, `dwFlags`, `idFromPlayer`, `idToPlayer`, `lpChat`). A real DirectPlay app cannot parse it. Unicode callers (B-06) are also read as ANSI.

**Fix:** build and deliver `DPMSG_CHAT` with `from = DPID_SYSMSG` (depends on B-05).

---

### B-22 — ID and group allocation *(Low, code)*

**Where:** `session.rs:110-134`, `:829-846`, `:861-886`, `:904-931`.

**What:**

- `create_group_impl` inserts the group under the returned ID before anyone checks it. `alloc_id` returns 0 on exhaustion, so a group would be stored under id 0. `create_group_entry_impl` then reports `CANTCREATEGROUP`, but the bogus entry stays. `create_group_in_group_impl` never checks and returns `S_OK` with id 0. This needs about 4 billion IDs, so it is unreachable in practice.
- `alloc_id` scans from 1 on every call: O(n) per allocation, O(n²) overall.
- Lowest-free-ID reuse means a destroyed player's ID is reused immediately, so late messages from the old player can be attributed to the new one. Real DirectPlay increments.
- Group `owner` is hard-coded to 1 and `flags` to 0 (`DPGROUP_STAGINGAREA`/`HIDDEN` are ignored).
- `AddGroupToGroup` supports a single parent only, and `DeleteGroupFromGroup` returns `S_OK` when the relation does not exist.

**Fix:** check the ID inside the `with_session` closure before inserting; use a monotonic "next id" cursor that skips used IDs.

---

### B-23 — Struct sizes not validated *(Low, code)*

**Where:** `session.rs:411-430` (`snapshot_desc`), `:1529`, `:1558`.

**What:** `&*(desc as *const DpSessionDesc2)` reads 80 bytes without checking `dwSize == 80`. A caller passing a smaller struct, or a `DPSESSIONDESC` v1 pointer, causes an over-read; real DirectPlay returns `DPERR_INVALIDPARAMS`. The same applies to the `EnumSessions` template. `set_session_desc_impl` also lets any caller rewrite the application GUID, instance GUID and max players. Real DirectPlay restricts `SetSessionDesc` to the host and to a subset of fields.

**Fix:** check `dw_size >= 80` and return `DPERR_INVALIDPARAMS`; restrict `SetSessionDesc` to the host.

---

### B-24 — Stale `host_addr` leaks into a hosting session *(Low, code)*

**Where:** `transport.rs:678-680`, `:691-697`, `:722-727`.

**What:** `EnumSessions` sets `host_addr` even when the app goes on to host. `targeted_route` and `announce_name` use `host_addr` as the relay, which is documented as "the host endpoint has no `host_addr`". After enumerate-then-create, the host would send unknown-target messages and `NAME_UPDATE`s to the previously discovered server.

**Fix:** clear `host_addr` in `start_host()`, or key the join target by session as in B-07.

---

### B-25 — Portability of pointer-layout code *(Low, code)*

**Where:** `session.rs:396-400` and `:720-724` (`write_unaligned(... as *mut usize ...)` at offsets 8 and 12), `:1542` (`ptr as u32`), `:494` (`get_session_desc` hard-codes offset 80), `:1537-1546` (`Vec<u8>` cast to `*const DpSessionDesc2`).

**What:** correct on `i686` (4-byte pointers), wrong on any 64-bit build. On x86_64 the two `usize` writes overlap (offset 8 writes 8 bytes, offset 12 writes 8 more), corrupting the name pointers; `ptr as u32` truncates; `size_of::<DpSessionDesc2>()` is 96, not 80. The host-run unit tests do not exercise these paths. A byte `Vec` is also not guaranteed 4-byte aligned for the struct cast (fine on x86, UB in Rust terms).

**Fix:** write explicit `u32` values under `#[cfg(target_pointer_width = "32")]`, add a crate-level `compile_error!` for other widths on the ABI modules, and copy with `ptr::copy_nonoverlapping` into a `DpSessionDesc2` value instead of casting the buffer. `GetPlayerName` and `write_dpname` are also duplicate implementations; share one.

---

### B-26 — Registry / COM edge cases *(Low, code)*

**Where:** `crates/win32-abi/src/lib.rs` (`registry::register_impl`, the `RegDeleteTreeW` branch); `dll/dplayx/src/lib.rs:84-104`.

**What:**

- `DllUnregisterServer` returns failure when a key does not exist (`RegDeleteTreeW` returns `ERROR_FILE_NOT_FOUND`). Unregistering something that is not registered should be `S_OK` (COM convention).
- If registering the first CLSID fails, the second is still attempted and the result is a half-registered state, not rolled back.
- `DllRegisterServer` failure returns `E_FAIL`; the conventional code is `SELFREG_E_CLASS`.
- `DirectPlayLobbyCreate*` accepts any provider GUID; as I recall the SDK, `lpGUIDSP` must be NULL (`DPERR_INVALIDPARAMS` otherwise) **(verify vs oracle)**.

**Fix:** treat `ERROR_FILE_NOT_FOUND` (2) as success for unregister; roll back on partial failure.

---

### B-27 — Class factory and lobby *(Low, code)*

**Where:** `com-runtime/src/lib.rs:529-568, 598-609`, `lobby.rs:185-231`.

**What:**

- `get_class_object` accepts either CLSID but returns the same factory. `CreateInstance` then gives DirectPlay objects for DirectPlay IIDs and lobby objects for lobby IIDs on **either** factory.
- `IID_IUnknown` is rejected for the class object (COM allows it).
- `enum_address` returns `DPERR_GENERIC` for an overrunning chunk; `DPERR_INVALIDPARAMS` is more appropriate.
- Lobby stub slots return `E_NOTIMPL`, so `Connect`, `CreateAddress`, `RunApplication` and `ReceiveLobbyMessage` do nothing. This is documented as a Phase 10 limitation.

---

### B-28 — Transport hygiene *(Low, code)*

**Where:** `transport.rs`.

- `host_loop` does `Err(_) => continue` on any `recv_from` error. A persistent error (not a timeout) spins a core at 100%.
- `join_host` sets the read timeout only on a socket it creates itself. A pre-existing socket (such as one with `poll_inbound`'s 1 ms timeout) would change the join wait behavior.
- DISCOVER (21 bytes, spoofable source) triggers an ANNOUNCE of ≥ 81 bytes: a small amplification primitive on a LAN.
- The session password travels in clear in JOIN and is compared with `==` (not constant time).
- `discover` broadcasts only to `255.255.255.255` and loopback, so multi-NIC and subnet-directed discovery is limited.
- `HOST_RUNNING.swap(true)` returning true makes `start_host` report success even if no socket exists.

---

### B-29 — Test harnesses that encode the bugs *(Info)*

- `winetest-main.rs:531-539`: `InitializeConnection` fed a synthetic blob (hides B-01).
- `winetest-main.rs:566-572`: `CancelPriority(mid, 0, 0)` (cements B-08).
- `winetest-main.rs:561`: `GetMessageQueue` expects `max=65535, num=1` (B-15).
- `winetest-main.rs:279-285`: `EnumPlayers` never checks `dwPlayerType` (B-09).
- `nettest-main.rs` and `perf-main.rs` rely on same-player and loopback echo; they would not catch B-02.
- Test-only: `regtest-main.rs` usage text omits `hklm-install`/`hklm-restore`; `perf-main.rs` has a redundant nested `unsafe`.
- Test coverage gaps worth adding: two-client join with a host group (B-03), enumerate-then-host (B-24), Unicode names (B-06), 2+ sessions (B-07).

---

### B-30 — Build and configuration notes *(Info)*

- `rust-toolchain.toml` pins `1.100.1`. I could not fetch it, but the workspace builds and tests cleanly on 1.97 stable.
- `catch_ffi` depends on `panic = "unwind"`. Nothing prevents a future `[profile.release] panic = "abort"`, which would silently turn every contained panic into a process abort. Pin it explicitly in the workspace `Cargo.toml`:
  ```toml
  [profile.release]
  panic = "unwind"
  ```
- `fix-export-ordinals.rs` reads correctly: it validates counts, remaps ordinals with a bounds-checked reader/writer and supports `--check`. It does not recompute the PE checksum, which is fine for lld output where the checksum is 0.
- 15 crates (`dplay2/3/4/8`, `dplay-lobby`, `*-engine`, `protocol-*`, `provider-api`, `transport`, `diagnostics`, `address-engine`) are `add()` placeholders with a test that tests nothing. Consider removing them from the workspace until they have content.
- `DPERR_QUEUEFULL` (0x88770162) is not a standard DirectPlay code, so games will not recognise it. It is returned from `Send` when the local queue is full.

---

## 4. Suggested order of work

1. **Quick, low-risk, high-value:** B-04 (flags), B-08 (`CancelPriority`), B-09 (enum type/flags), B-10 (`CreatePlayer` data), B-01 (`InitializeConnection`), B-19 (ANNOUNCE sanitising), B-13 (`GetCaps`), B-12.1 (AddRef).
2. **Delivery model:** B-02 + B-03 together (`local` flag, assigned ID). Fix before adding system messages.
3. **Protocol work:** B-07, B-16, B-17, then B-05 (system messages and replication), with B-18 (groups, reliability) alongside.
4. **Interface work:** B-06 (Unicode vtable) and per-object state (B-12.3).
5. **Cleanup:** B-14 (raw name bytes), B-20 to B-28, plus the harness updates in B-29.

---

## Appendix A — Verification output

Throwaway tests added to a **copy** of `crates/com-runtime` (host x86_64, rustc 1.97.0), run with `cargo test -p com-runtime zz_scratch -- --nocapture --test-threads=1`:

```
V1 InitializeConnection(EnumConnections blob) hr=0x80070057 first_u32=0x1318f560
V2 Open(CREATE) hr=0x0; desc.dwFlags=0x44 -> stored session flags=0x2
V2 announced dwFlags=0x2
V3 send(1->2) hr=0x0; local Receive hr=0x0 from=1 to=2 data="secret-to-peer"
V4 CancelPriority(min=1,max=100) hr=0x0; queue len afterwards=0 (was 1)
V5 EnumPlayers cb(id,dwPlayerType,dwFlags)=[(1, 0, 0)]  (DPPLAYERTYPE_PLAYER is 1)
V6 CreatePlayer(lpData=[9,9,9,9]) hr=0x0; GetPlayerData hr=0x0 size=0
V7 host group id=2; host assigned JOIN_ACK id=3; client CreatePlayer would allocate id=2
V8 CP1252 'José' -> "Jos�"; UTF-16 'Alice' read as ANSI -> "A"
```

To reproduce, add `#[cfg(test)] mod zz_scratch;` to `crates/com-runtime/src/lib.rs`. The test file needs `SessionInner::reset` and `alloc_id` made `pub` for V7, plus access to the `pub(crate)` helpers. It then calls the extern slot functions directly (`initialize_connection`, `open`, `send`, `receive`, `cancel_priority`, `enum_players`, `create_player`, `get_player_data`, `read_cstr`) the same way the existing in-crate tests do.

## Appendix B — Checked and found correct

- All 53 `IDirectPlay4` vtable slots: order, count and stdcall `ret N` sizes. All 19 lobby slots (arity and order).
- All GUID constants (≈35) and the `DPERR_*` HRESULT values (except the acknowledged `DPERR_QUEUEFULL`).
- Struct sizes: `DPCAPS` 40, `DPSESSIONDESC2` 80 (32-bit), `DPSESSIONDESC` 124, `DPADDRESS` 20.
- `build_address_list` (105 bytes, chunk offsets) and `append_chunk`.
- DPX1 codec: all lengths are bounds-checked on decode, u16 lengths are capped on encode, and there is a truncation and mutation fuzz test.
- Host-side sender-address resolution for MSG/NAME_UPDATE/LEAVE; password gate; DISCOVER app filter; inbound queue caps; the generation counter that retires old host workers.
- Callback invocation happens with no session lock held (no re-entrancy deadlock), and the lock order session ↔ transport is consistently non-nested.
- `catch_ffi` wraps every extern slot; `DirectPlayEnumerate{A,W}` correctly use `Option<fn>` so NULL is checked.
