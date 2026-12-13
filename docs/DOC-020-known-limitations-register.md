# DOC-020 Known Limitations Register — DPlayX Rust

Document ID: DPLAYX-SDLC-001 / DOC-020
Version: 0.1 (created in Phase 17 pass, EV-037 — 2026-12-12)
Published per DEC-006 / blueprint §18.1 criterion 16. Each entry:
limitation, impact, evidence, status. “Accepted” = documented Dev
behavior; “Pending” = needs the stated evidence/environment.

## Functional limitations

1. DirectPlay 8 not implemented (DEC-007). Status: Unsupported,
   deliberately out of Stable declared scope. Inventory retained in
   evidence/interfaces/dp8-inventory.*.
2. DPX1 UDP wire format is a Dev COMPATIBILITY-DECISION, not
   Microsoft-oracle wire compatible (evidence/interfaces/udp-protocol.md).
   Our endpoints interoperate with each other only.
3. Single shared inbound queue (no per-endpoint routing). Accepted;
   per-endpoint routing is a later refinement.
4. Oversized messages: payloads over the DPX1 datagram cap
   (65,490 bytes data = 65,507 datagram − 17 header) cannot traverse
   the wire. With a transport socket active, Send/SendEx now return
   DPERR_SENDTOOBIG (EV-046, fixed) instead of silently dropping;
   loopback-only sends (no socket) still deliver locally up to the
   16 MiB API copy limit.
   Player/group data updates are also rejected with
   DPERR_SENDTOOBIG when their packet payload exceeds the UDP cap;
   CreateGroup/CreateGroupInGroup include their encoded name and
   framing overhead in that limit. These limits apply only while a
   transport socket is active.
   Fragmentation not implemented (DPX1 v2). Note DPCAPS
   dwMaxBufferSize remains the oracle-measured 0xffffffff (EV-016) —
   apps must not size sends from caps alone on DPX1.
5. Client targeted sends to non-host players relay through the host
   (EV-035); direct client-to-client addressing does not exist.
6. Lobby vtable exposes slots 0–18 (measured range); slots >=19 have
   UNKNOWN arity in the oracle catalogue and are not exposed.
   DirectPlayLobbyCreateA/W return the singleton lobby object
   (EV-035); oracle differential for these exports is pending.
   Unimplemented lobby slots return E_NOTIMPL (EV-051). Lobby
   slot 14: the retail game probes it expecting
   DPERR_BUFFERTOOSMALL + size-out write (then allocs and
   re-calls); our stub's clean failure takes the game's error
   path, but full probe semantics await differential capture
   (phase21-zips.txt).   QI note: our whitelist serves Unicode IIDs
   incl. IID_IDirectPlay4(W); third-party contract tests assert
   the oracle rejects them (shc-p2p-hd R-07) — unresolved
   conflict, differential needed. Standing rule (owner,
   2026-12-12): universal DirectPlay through v4 only — no
   game-specific behavior; third-party game field reports are
   reference evidence only (phase21-zips.txt).
7. Create* / StartSession Open-state guards (EV-036) follow our own
   session model (EV-033 rationale). Oracle behavior for pre-Open
   calls is UNKNOWN (no differential evidence); guards may differ
   from oracle in edge cases.
8. SendChatMessage validates DPCHAT.dwSize covers the message
   pointer field before reading it (EV-044, fixed 2026-12-12;
   previously unchecked — EV-037 review item, resolved).
9. alloc_id exhaustion (~2^32 live entities) returns the 0 sentinel
   as a fallible result — no panic path (EV-045, fixed 2026-12-12;
   callers map to DPERR_CANTCREATEPLAYER/GROUP or suppressed
   JOIN_ACK). Unreachable in practice (memory exhausted first).
9a. Platform floor is Windows 10: Rust std imports
   bcryptprimitives.dll (ProcessPrng) and
   api-ms-win-core-synch-l1-2-0.dll (WaitOnAddress) — LoadLibrary
   fails on Windows 7/8 (EV-048). No win7 thunking in Dev scope.
9b. Legacy DirectPlayEnumerateA/W return only the TCP/IP provider
   (archive-observed single-SP behavior), while EnumConnections
   (slot 35) lists Serial/Modem/TCPIP; SP version fields are 0.
   Divergence documented, behavior retained (EV-048 review).

## Security limitations

10. UDP source addresses are trusted after JOIN registration
    (resolve_sender). There is no per-session token/HMAC: a LAN
    attacker who can spoof a joined peer's IP:port can impersonate
    it for MSG/NAME_UPDATE/LEAVE. This matches oracle-era DP UDP
    trust model; a token design is scoped as DPX1 v2 work (F1).
11. No rate limiting on JOIN or global rate limit on DISCOVER.
    Host ANNOUNCE responses are limited per source to one per 500 ms,
    with a bounded 256-source cache; a full cache can temporarily
    defer responses to new sources. DISCOVER requires
    wildcard-or-exact application GUID match (EV-033) to receive
    ANNOUNCE. Session passwords ARE enforced on JOIN (EV-041, fixed)
    — but the password travels in plaintext DPX1 framing and provides
    no protection against the spoofing in item 10; do not treat it
    as a cryptographic control.

## Verification limitations (evidence gaps, not code defects)

12. Oracle runtime differential partial: executed on the
    self-hosted oracle PC (EV-052..054, phase22) with retained
    divergences (items 17-19). Wine and hosted-CI differentials
    remain unavailable (Microsoft binary cannot initialize under
    Wine, no registered service providers; CI images lack
    System32\dplayx.dll); static parity (identity/exports/
    ordinals) is verified. A repeat differential needs the
    legacy Windows oracle environment (P2/F16).
13. Commercial application exercised at menu level only: Stronghold
    Crusader Extreme HD (GOG, user's own copy) launched on genuine
    Windows (windows-latest CI run 49080437130) with our dplayx.dll
    beside the exe reached its interactive title menu and stayed
    alive (EV-061, evidence/tests/phase25-game-menu.jpg). Gameplay
    and multiplayer sessions are not yet driven (input automation
    pending); broader application compatibility remains Unknown.
14. Windows performance baselines are recorded for ours on
    windows-latest (EV-056) and for both sides on the oracle PC
    (phase22, EV-054); REQ-PERF-001/002 remain Draft-partial
    pending G-review, and oracle perf on hosted images is
    unmeasured.
15. Clean-machine install test pending (OPS-002). Registration-level
    install/unregister is Wine-verified (EV-037); full clean-machine
    deployment (copy DLL, register, run game) is not yet executed.
16. Builds are not byte-reproducible across build directories/times
    (PE timestamp + PDB GUID per link; SOURCE_DATE_EPOCH does not
    fully stabilize lld output). Clean-copy builds from tracked
    files succeed and pass ordinal checks (EV-037); canonical
    artifact hashes are recorded per build instead.

17. Oracle differential divergences retained (EV-052..054, phase22):
    QI returns the singleton pointer with no per-interface refcount
    (Microsoft: distinct subobjects); DPIDs sequential from 1
    (Microsoft: large allocation ids); DPCAPS dwMaxBufferSize is
    the catalogue u32::MAX (Microsoft TCP/IP SP reports 0xFFC7);
    GetPlayerAddress returns the 105-byte catalogue blob
    (Microsoft real TCP/IP blob is 142 bytes); slot18 pre-Open bad
    id returns DPERR_INVALIDPLAYER (Microsoft 4A: E_NOTIMPL);
    slot13 with NULL desc enumerates the hosted session (Microsoft:
    E_INVALIDARG); slot17 counts application messages only
    (Microsoft also counts system messages). These are recorded
    COMPATIBILITY-DECISION candidates for the G13 review.
18. COM activation via registry (CoCreateInstance) is proven only
    via the registration lifecycle + direct factory on windows-latest
    (EV-038); on the oracle PC it fails for the Microsoft DLL itself
    (0x80040154, interactive and service) and SysWOW64 file swap is
    denied by TrustedInstaller ACLs — activation-on-oracle remains
    unexecuted (EV-052).
19. The differential harness on the Microsoft DLL reached 46/68
    checks in run 48984512217 (crash at a second in-process
    Open(CREATE), s3) and 66/68 in run 48985296305; later checks
    (chat/queue/cancel/secure-open) have oracle evidence only from
    catalogue/field reports if a given run stops early (EV-054).

20. QUEUEFULL is inferred, not oracle-measured:
    DPERR_QUEUEFULL 0x88770162 comes from dplay.h
    (crates/dplay-types/src/hresults.rs), and the queue caps it
    guards (65535 messages / 64 MiB, EV-055) are ours.
    Microsoft's queue-full return value and limits are still to
    be probed on a legacy Windows oracle (phase23 follow-up);
    COMPATIBILITY-DECISION candidate for the G-review.
21. JOIN registers a joiner under the placeholder name
    "Guest": at Open(DPOPEN_JOIN) time the local player does
    not exist yet (CreatePlayer, which carries the real name,
    runs after Open returns), so join_host cannot send the real
    name in the JOIN packet. CreatePlayer's NAME_UPDATE
    corrects it on the host; observers briefly see "Guest"
    for a fresh joiner. Accepted (API ordering; bug-hunt
    report item 3).
22. Peer-originated group replication is owner-only and
    remotely capped (bug hunt 2, EV-065): a joined peer may
    only create/modify/delete/reparent/reown groups it owns;
    remote names are capped at 4096 bytes and remote entity
    creation stops at 4096 players+groups; remote parents
    cannot create cycles. The host path (sender 0) stays
    authoritative. A client game that creates groups with
    owner 0 or another player's id will not replicate those
    groups through the host. Accepted security bound;
    oracle group-authorization semantics unprobed (P2).

## Explicitly not limitations (verified behavior retained)

- Main-object Release returning 1 is the documented MO-02 archive
  quirk (oracle-matched), not a refcount bug.
- catch_ffi cannot contain panics originating inside the caller's
  own extern "system" callback frames (nounwind by ABI definition);
  panics in our frames return DPERR_EXCEPTION (EV-034).
