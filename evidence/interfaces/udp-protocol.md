# DPlayX Dev UDP Transport Protocol ("DPX1")

Status: COMPATIBILITY-DECISION (Dev). This protocol is DPlayX's own
transport design for the terminal-only Dev milestone (DEC-006). It is
deliberately simple and is NOT claimed wire-compatible with Microsoft's
DirectPlay runtime: no differential packet capture against the oracle
exists yet (DOC-003 protocol row remains UNKNOWN for the native wire
format). A future Phase 3/11 differential capture may replace this
format wholesale behind the same transport interface.

## Endpoint model

- Host: `Open(DPOPEN_CREATE)` binds UDP `0.0.0.0:47747` and spawns the
  listener thread. Port 47747 is a DPlayX decision (not an oracle
  observed value).
- Client: `EnumSessions` in Idle state broadcasts DISCOVER and collects
  ANNOUNCE replies until the caller's timeout (clamped 500..10000 ms,
  0 = 2000 ms). First responder becomes the join target.
- `Open(DPOPEN_JOIN)` sends JOIN to the discovered host and waits up to
  3 s for JOIN_ACK. The host allocates the joiner a player ID in the
  shared player/group ID space and registers the sender address as that
  player's peer. The client keeps host player 1 mapped to the host
  address. (Client flow: discover → join → CreatePlayer; the client's
  locally allocated ID matches the host-assigned ID when the joiner is
  the next free ID, which holds for the standard flow.) The JOIN
  packet's name field carries the placeholder "Guest": the real
  player name cannot exist before CreatePlayer (called after Open
  returns), which announces it via NAME_UPDATE; hosts/peers
  briefly see "Guest" for a fresh joiner (DOC-020 item 21).
- MSG packets are routed by player ID (0 = all peers). Inbound MSG
  packets enter the same FIFO queue as local loopback Sends
  (`Receive`/`GetMessageCount` poll the socket first on clients; the
  host listener thread enqueues directly).
- `Close` stops the listener and drops socket state.
- ANNOUNCE payload is the 80-byte DPSESSIONDESC2 blob plus inline
  session-name string. The session_name pointer inside the blob is
  relocated to point into the received buffer before EnumSessions
  callbacks fire (host addresses are meaningless cross-process).
- If bind/join/discovery fails, endpoints degrade to the documented
  local-only semantics of Phase 10 (Open still succeeds locally).

## Wire format

All integers little-endian. Common header: magic "DPX1" (4 bytes) +
type u8.

| Type | Name     | Payload                                          |
|------|----------|--------------------------------------------------|
| 1    | DISCOVER | application GUID (16 bytes, Windows layout)      |
| 2    | ANNOUNCE | DPSESSIONDESC2 blob (80 bytes + name + NUL)      |
| 3    | JOIN     | u16 name length + name bytes (no NUL)            |
| 4    | JOIN_ACK | u32 assigned player ID + u16 roster count + entries (u32 id + u16 name-len + name bytes, host first) |
| 5    | MSG      | u32 from + u32 to + u32 flags + data bytes; host enqueues locally and relays to recipient peer (or all other peers when to=0, never back to sender) |
| 6    | LEAVE    | u32 player ID; sent on Close when joined; host resolves by sender address first |
| 7    | NAME_UPDATE | u32 player ID + u16 name-len + name bytes (client announces its real CreatePlayer name) |

Decoding is bounds-checked: wrong magic, unknown type, or truncated
payloads are dropped silently. Maximum packet 65507 bytes.

## Verification

Two-process Wine test (evidence/tests/nettest-main.rs): host process
creates "DevRoom", client discovers it via EnumSessions
(name=DevRoom after pointer relocation), joins (assigned ID 2),
sends "ping-from-client" (host Receive pops it from=2), host replies
"pong-from-host" (client Receive pops it from=1). Both processes exit
0. See EV-026 in DOC-018.
