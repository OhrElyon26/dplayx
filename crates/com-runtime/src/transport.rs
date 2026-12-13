//! Phase 11 UDP transport (Dev scope).
//!
//! Wire format "DPX1" (documented in evidence/interfaces/udp-protocol.md):
//!   magic[4] | type u8 | payload
//!   DISCOVER(1): app-guid[16]
//!   ANNOUNCE(2): session-desc blob (80-byte DPSESSIONDESC2 + name)
//!   JOIN(3):     u16 name-len LE + name bytes
//!                [+ u16 pw-len LE + password bytes] (EV-041, optional)
//!   JOIN_ACK(4): u32 assigned-player-id LE
//!   MSG(5):      from u32 | to u32 | flags u32 | data
//!   LEAVE(6):    u32 player-id LE
//!
//! This is the DPlayX Dev transport: host listens on UDP_PORT, clients
//! discover via broadcast/loopback DISCOVER, join, and exchange MSG
//! packets that enter the same local queue as loopback Sends. It is NOT
//! claimed wire-compatible with Microsoft's runtime (no differential
//! capture exists; see DOC-003). Port 47747 is a COMPATIBILITY-DECISION.

use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use dplay_types::Guid;

pub const UDP_PORT: u16 = 47747;
pub(crate) const MAX_PACKET: usize = 65507;
/// Largest payload that fits one DPX1 MSG datagram (EV-046):
/// MAX_PACKET minus header(5) + from/to/flags(12).
pub(crate) const MAX_REMOTE_DATA: usize = MAX_PACKET - 17;
/// Largest payload for player/group data packets (header + entity ID).
pub(crate) const MAX_ENTITY_DATA: usize = MAX_PACKET - 9;
const MAGIC: &[u8; 4] = b"DPX1";
const T_DISCOVER: u8 = 1;
const T_ANNOUNCE: u8 = 2;
const T_JOIN: u8 = 3;
const T_JOIN_ACK: u8 = 4;
const T_MSG: u8 = 5;
const T_LEAVE: u8 = 6;
const T_NAME_UPDATE: u8 = 7;
const T_JOIN_REJECT: u8 = 8;
const T_HOST_CLOSED: u8 = 9;
const T_PLAYER_DATA: u8 = 10;
const T_GROUP_ADD: u8 = 11;
const T_GROUP_DEL: u8 = 12;
const T_GROUP_DATA: u8 = 13;
const T_GROUP_NAME: u8 = 14;
const T_GROUP_MEMBER: u8 = 15;
const T_GROUP_PARENT: u8 = 16;
const T_GROUP_OWNER: u8 = 17;
const ANNOUNCE_RATE_WINDOW: Duration = Duration::from_millis(500);
const MAX_ANNOUNCE_RATE_ENTRIES: usize = 256;

/// JOIN_REJECT reasons (B-16).
pub const REJECT_WRONG_PASSWORD: u8 = 1;
pub const REJECT_NO_NEW_PLAYERS: u8 = 2;

#[derive(Debug, PartialEq)]
pub enum Packet {
    Discover {
        app: [u8; 16],
    },
    Announce {
        blob: Vec<u8>,
    },
    Join {
        name: Vec<u8>,
        password: Vec<u8>,
    },
    JoinAck {
        id: u32,
        roster: Vec<(u32, Vec<u8>)>,
    },
    NameUpdate {
        id: u32,
        name: Vec<u8>,
    },
    Msg {
        from: u32,
        to: u32,
        flags: u32,
        data: Vec<u8>,
    },
    Leave {
        id: u32,
    },
    JoinReject {
        reason: u8,
    },
    HostClosed,
    PlayerData {
        id: u32,
        data: Vec<u8>,
    },
    GroupAdd {
        id: u32,
        parent: u32,
        owner: u32,
        flags: u32,
        name: Vec<u8>,
        data: Vec<u8>,
    },
    GroupDel {
        id: u32,
    },
    GroupData {
        id: u32,
        data: Vec<u8>,
    },
    GroupName {
        id: u32,
        name: Vec<u8>,
    },
    GroupMember {
        group: u32,
        player: u32,
        add: bool,
    },
    GroupParent {
        parent: u32,
        group: u32,
        add: bool,
    },
    GroupOwner {
        group: u32,
        new_owner: u32,
        old_owner: u32,
    },
}

fn header(ty: u8) -> Vec<u8> {
    let mut v = Vec::with_capacity(5);
    v.extend_from_slice(MAGIC);
    v.push(ty);
    v
}

pub fn encode_discover(app: &Guid) -> Vec<u8> {
    let mut v = header(T_DISCOVER);
    v.extend_from_slice(&win32_abi::guid_bytes(app));
    v
}

pub fn encode_announce(blob: &[u8]) -> Vec<u8> {
    let mut v = header(T_ANNOUNCE);
    v.extend_from_slice(blob);
    v
}

/// Names/counts travel as u16 lengths on the wire. Cap instead of
/// wrapping (`len() as u16` at 65536+ silently corrupted the packet:
/// length field disagreed with the payload written). Hunt 2026-12-12.
fn capped(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.len().min(u16::MAX as usize)]
}

pub fn encode_join(name: &[u8]) -> Vec<u8> {
    encode_join_pw(name, &[])
}

/// JOIN with session password (EV-041): appended u16 len + bytes
/// after the name. Old-format packets (no trailing field) decode
/// with an empty password, and old decoders ignore the trailing
/// field — wire-compatible both ways; enforcement only bites when
/// the host session has a password set.
pub fn encode_join_pw(name: &[u8], password: &[u8]) -> Vec<u8> {
    let mut v = header(T_JOIN);
    let name = capped(name);
    v.extend_from_slice(&(name.len() as u16).to_le_bytes());
    v.extend_from_slice(name);
    let password = capped(password);
    v.extend_from_slice(&(password.len() as u16).to_le_bytes());
    v.extend_from_slice(password);
    v
}

/// Host-side password gate (EV-041): an empty session password
/// means open session; otherwise the offered password must match.
/// B-28: constant-time content compare (length mismatch still
/// short-circuits the fold result, but secret bytes are never
/// compared with an early exit).
fn join_password_ok(expected: &[u8], offered: &[u8]) -> bool {
    if expected.is_empty() {
        return true;
    }
    if expected.len() != offered.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (a, b) in expected.iter().zip(offered.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

pub fn encode_join_ack(id: u32, roster: &[(u32, &[u8])]) -> Vec<u8> {
    let mut v = header(T_JOIN_ACK);
    v.extend_from_slice(&id.to_le_bytes());
    let count = roster.len().min(u16::MAX as usize);
    v.extend_from_slice(&(count as u16).to_le_bytes());
    for (pid, name) in roster.iter().take(count) {
        let name = capped(name);
        v.extend_from_slice(&pid.to_le_bytes());
        v.extend_from_slice(&(name.len() as u16).to_le_bytes());
        v.extend_from_slice(name);
    }
    v
}

pub fn encode_name_update(id: u32, name: &[u8]) -> Vec<u8> {
    let mut v = header(T_NAME_UPDATE);
    v.extend_from_slice(&id.to_le_bytes());
    let name = capped(name);
    v.extend_from_slice(&(name.len() as u16).to_le_bytes());
    v.extend_from_slice(name);
    v
}

pub fn encode_msg(from: u32, to: u32, flags: u32, data: &[u8]) -> Vec<u8> {
    let mut v = header(T_MSG);
    v.extend_from_slice(&from.to_le_bytes());
    v.extend_from_slice(&to.to_le_bytes());
    v.extend_from_slice(&flags.to_le_bytes());
    v.extend_from_slice(data);
    v
}

pub fn encode_leave(id: u32) -> Vec<u8> {
    let mut v = header(T_LEAVE);
    v.extend_from_slice(&id.to_le_bytes());
    v
}

pub fn encode_join_reject(reason: u8) -> Vec<u8> {
    let mut v = header(T_JOIN_REJECT);
    v.push(reason);
    v
}

pub fn encode_host_closed() -> Vec<u8> {
    header(T_HOST_CLOSED)
}

pub fn encode_player_data(id: u32, data: &[u8]) -> Vec<u8> {
    let mut v = header(T_PLAYER_DATA);
    v.extend_from_slice(&id.to_le_bytes());
    v.extend_from_slice(data);
    v
}

fn put_len_bytes(v: &mut Vec<u8>, bytes: &[u8]) {
    let bytes = capped(bytes);
    v.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
    v.extend_from_slice(bytes);
}

pub fn encode_group_add(
    id: u32,
    parent: u32,
    owner: u32,
    flags: u32,
    name: &[u8],
    data: &[u8],
) -> Vec<u8> {
    let mut v = header(T_GROUP_ADD);
    v.extend_from_slice(&id.to_le_bytes());
    v.extend_from_slice(&parent.to_le_bytes());
    v.extend_from_slice(&owner.to_le_bytes());
    v.extend_from_slice(&flags.to_le_bytes());
    put_len_bytes(&mut v, name);
    put_len_bytes(&mut v, data);
    v
}

pub fn encode_group_del(id: u32) -> Vec<u8> {
    let mut v = header(T_GROUP_DEL);
    v.extend_from_slice(&id.to_le_bytes());
    v
}

pub fn encode_group_data(id: u32, data: &[u8]) -> Vec<u8> {
    let mut v = header(T_GROUP_DATA);
    v.extend_from_slice(&id.to_le_bytes());
    v.extend_from_slice(data);
    v
}

pub fn encode_group_name(id: u32, name: &[u8]) -> Vec<u8> {
    let mut v = header(T_GROUP_NAME);
    v.extend_from_slice(&id.to_le_bytes());
    put_len_bytes(&mut v, name);
    v
}

pub fn encode_group_member(group: u32, player: u32, add: bool) -> Vec<u8> {
    let mut v = header(T_GROUP_MEMBER);
    v.extend_from_slice(&group.to_le_bytes());
    v.extend_from_slice(&player.to_le_bytes());
    v.push(if add { 1 } else { 0 });
    v
}

pub fn encode_group_parent(parent: u32, group: u32, add: bool) -> Vec<u8> {
    let mut v = header(T_GROUP_PARENT);
    v.extend_from_slice(&parent.to_le_bytes());
    v.extend_from_slice(&group.to_le_bytes());
    v.push(if add { 1 } else { 0 });
    v
}

pub fn encode_group_owner(group: u32, new_owner: u32, old_owner: u32) -> Vec<u8> {
    let mut v = header(T_GROUP_OWNER);
    v.extend_from_slice(&group.to_le_bytes());
    v.extend_from_slice(&new_owner.to_le_bytes());
    v.extend_from_slice(&old_owner.to_le_bytes());
    v
}

/// Read a u16-length-prefixed field at `off`; (bytes, next_off).
fn read_len_bytes(p: &[u8], off: usize) -> Option<(Vec<u8>, usize)> {
    if p.len() < off.checked_add(2)? {
        return None;
    }
    let n = u16::from_le_bytes([p[off], p[off + 1]]) as usize;
    let start = off.checked_add(2)?;
    let end = start.checked_add(n)?;
    if p.len() < end {
        return None;
    }
    Some((p[start..end].to_vec(), end))
}

fn read_u32_at(p: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    if p.len() < end {
        return None;
    }
    Some(u32::from_le_bytes([
        p[off],
        p[off + 1],
        p[off + 2],
        p[off + 3],
    ]))
}

pub fn decode(bytes: &[u8]) -> Option<Packet> {
    if bytes.len() < 5 || &bytes[0..4] != MAGIC {
        return None;
    }
    let ty = bytes[4];
    let p = &bytes[5..];
    match ty {
        T_DISCOVER => {
            if p.len() != 16 {
                return None;
            }
            let mut app = [0u8; 16];
            app.copy_from_slice(p);
            Some(Packet::Discover { app })
        }
        T_ANNOUNCE => Some(Packet::Announce { blob: p.to_vec() }),
        T_JOIN => {
            if p.len() < 2 {
                return None;
            }
            let n = u16::from_le_bytes([p[0], p[1]]) as usize;
            let end = 2usize.checked_add(n)?;
            if p.len() < end {
                return None;
            }
            // Optional trailing password (EV-041); absent in
            // old-format packets.
            let password = if p.len() >= end + 2 {
                let plen = u16::from_le_bytes([p[end], p[end + 1]]) as usize;
                let pend = end.checked_add(2)?.checked_add(plen)?;
                if p.len() < pend {
                    return None;
                }
                p[end + 2..pend].to_vec()
            } else {
                Vec::new()
            };
            Some(Packet::Join {
                name: p[2..end].to_vec(),
                password,
            })
        }
        T_JOIN_ACK => {
            if p.len() < 6 {
                return None;
            }
            let id = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            let count = u16::from_le_bytes([p[4], p[5]]) as usize;
            let mut roster = Vec::new();
            let mut off = 6usize;
            for _ in 0..count {
                let hdr_end = off.checked_add(6)?;
                if p.len() < hdr_end {
                    return None;
                }
                let pid = u32::from_le_bytes([p[off], p[off + 1], p[off + 2], p[off + 3]]);
                let nlen = u16::from_le_bytes([p[off + 4], p[off + 5]]) as usize;
                off = hdr_end;
                let end = off.checked_add(nlen)?;
                if p.len() < end {
                    return None;
                }
                roster.push((pid, p[off..end].to_vec()));
                off = end;
            }
            Some(Packet::JoinAck { id, roster })
        }
        T_NAME_UPDATE => {
            if p.len() < 6 {
                return None;
            }
            let id = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            let n = u16::from_le_bytes([p[4], p[5]]) as usize;
            let end = 6usize.checked_add(n)?;
            if p.len() < end {
                return None;
            }
            Some(Packet::NameUpdate {
                id,
                name: p[6..end].to_vec(),
            })
        }
        T_MSG => {
            if p.len() < 12 {
                return None;
            }
            Some(Packet::Msg {
                from: u32::from_le_bytes([p[0], p[1], p[2], p[3]]),
                to: u32::from_le_bytes([p[4], p[5], p[6], p[7]]),
                flags: u32::from_le_bytes([p[8], p[9], p[10], p[11]]),
                data: p[12..].to_vec(),
            })
        }
        T_LEAVE => {
            if p.len() < 4 {
                return None;
            }
            Some(Packet::Leave {
                id: u32::from_le_bytes([p[0], p[1], p[2], p[3]]),
            })
        }
        T_JOIN_REJECT => {
            if p.len() < 1 {
                return None;
            }
            Some(Packet::JoinReject { reason: p[0] })
        }
        T_HOST_CLOSED => Some(Packet::HostClosed),
        T_PLAYER_DATA => {
            let id = read_u32_at(p, 0)?;
            Some(Packet::PlayerData {
                id,
                data: p[4..].to_vec(),
            })
        }
        T_GROUP_ADD => {
            let id = read_u32_at(p, 0)?;
            let parent = read_u32_at(p, 4)?;
            let owner = read_u32_at(p, 8)?;
            let flags = read_u32_at(p, 12)?;
            let (name, off) = read_len_bytes(p, 16)?;
            let (data, _) = read_len_bytes(p, off)?;
            Some(Packet::GroupAdd {
                id,
                parent,
                owner,
                flags,
                name,
                data,
            })
        }
        T_GROUP_DEL => Some(Packet::GroupDel {
            id: read_u32_at(p, 0)?,
        }),
        T_GROUP_DATA => {
            let id = read_u32_at(p, 0)?;
            Some(Packet::GroupData {
                id,
                data: p[4..].to_vec(),
            })
        }
        T_GROUP_NAME => {
            let id = read_u32_at(p, 0)?;
            let (name, _) = read_len_bytes(p, 4)?;
            Some(Packet::GroupName { id, name })
        }
        T_GROUP_MEMBER => {
            if p.len() < 9 {
                return None;
            }
            Some(Packet::GroupMember {
                group: read_u32_at(p, 0)?,
                player: read_u32_at(p, 4)?,
                add: p[8] != 0,
            })
        }
        T_GROUP_PARENT => {
            if p.len() < 9 {
                return None;
            }
            Some(Packet::GroupParent {
                parent: read_u32_at(p, 0)?,
                group: read_u32_at(p, 4)?,
                add: p[8] != 0,
            })
        }
        T_GROUP_OWNER => {
            if p.len() < 12 {
                return None;
            }
            Some(Packet::GroupOwner {
                group: read_u32_at(p, 0)?,
                new_owner: read_u32_at(p, 4)?,
                old_owner: read_u32_at(p, 8)?,
            })
        }
        _ => None,
    }
}

// ------------------------------------------------------------- state

struct TransportInner {
    socket: Option<UdpSocket>,
    host_addr: Option<SocketAddr>,
    /// B-07: discovery responders keyed by session instance GUID
    /// (DPSESSIONDESC2.guidInstance at blob offset 8), so Open(JOIN)
    /// joins the session the application actually selected.
    discovered: HashMap<[u8; 16], SocketAddr>,
    peers: HashMap<u32, SocketAddr>,
    join_password: Vec<u8>,
}

static TRANSPORT: OnceLock<Mutex<TransportInner>> = OnceLock::new();
static HOST_RUNNING: AtomicBool = AtomicBool::new(false);
/// Host-listener generation (EV-035, was a single bool). Bumped on
/// stop and on each spawn; a worker only serves packets while its
/// captured generation is current, so a worker left inside its
/// 200 ms recv window across a rapid Close -> Open(CREATE) exits
/// instead of coexisting with the new session's listener.
static HOST_GENERATION: AtomicU64 = AtomicU64::new(0);

fn host_gen_current(mine: u64, current: u64) -> bool {
    mine == current
}

fn lock() -> MutexGuard<'static, TransportInner> {
    TRANSPORT
        .get_or_init(|| {
            Mutex::new(TransportInner {
                socket: None,
                host_addr: None,
                discovered: HashMap::new(),
                peers: HashMap::new(),
                join_password: Vec::new(),
            })
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Player ID registered for a sender address, if any. Host-side
/// MSG/NAME_UPDATE must act on this — never on the packet's claimed
/// `from`/`id` field: any UDP sender could otherwise spoof the host
/// (id 1) or inject messages without ever JOINing. Hunt 2026-12-12
/// (same sender-address pattern as the LEAVE fix, bug 3.2).
fn resolve_sender(peers: &HashMap<u32, SocketAddr>, addr: SocketAddr) -> Option<u32> {
    peers.iter().find(|(_, a)| **a == addr).map(|(id, _)| *id)
}

/// A DISCOVER asks for a specific application GUID (all-zero = any).
/// The host only ANNOUNCEs when the request is wildcard or matches
/// its own application GUID — otherwise a session desc leaks to
/// unrelated applications (the client-side filter alone was the only
/// barrier). Hunt 2026-12-12.
fn discover_matches(app: &[u8; 16], session_app: &Guid) -> bool {
    *app == [0u8; 16] || *app == win32_abi::guid_bytes(session_app)
}

pub(crate) fn group_add_fits_packet(name_len: usize, data_len: usize) -> bool {
    name_len <= u16::MAX as usize
        && data_len <= u16::MAX as usize
        && name_len
            .checked_add(data_len)
            .and_then(|size| size.checked_add(25))
            .is_some_and(|size| size <= MAX_PACKET)
}

fn should_announce(
    last_announce: &mut HashMap<SocketAddr, Instant>,
    addr: SocketAddr,
    now: Instant,
) -> bool {
    if last_announce
        .get(&addr)
        .is_some_and(|last| now.saturating_duration_since(*last) < ANNOUNCE_RATE_WINDOW)
    {
        return false;
    }

    if last_announce.len() >= MAX_ANNOUNCE_RATE_ENTRIES {
        last_announce.retain(|_, last| now.saturating_duration_since(*last) < ANNOUNCE_RATE_WINDOW);
        if last_announce.len() >= MAX_ANNOUNCE_RATE_ENTRIES {
            return false;
        }
    }

    last_announce.insert(addr, now);
    true
}

/// An ANNOUNCE blob is handed to the EnumSessions callback as a
/// DPSESSIONDESC2 (80 bytes) plus a NUL-terminated session_name at
/// offset 80. A shorter blob, or a name with no NUL inside the blob,
/// makes the callback read past our allocation. Any LAN sender can
/// emit such a datagram, so discovery drops it here (EV-034).
fn valid_announce_blob(blob: &[u8]) -> bool {
    blob.len() >= 81 && blob[80..].contains(&0)
}

/// Client-side source gate: only the discovered host may feed the
/// inbound queue. No discovered host means no trusted source at all
/// (EV-034; previously the None case accepted any sender).
fn source_allowed(src: SocketAddr, expected_host: Option<SocketAddr>) -> bool {
    matches!(expected_host, Some(host) if host == src)
}

/// Encode a MSG for the wire, or None when it cannot fit one maximum
/// datagram. Oversized payloads are dropped rather than sent: the
/// OS/recv buffer would truncate the datagram and the peer would
/// decode a silently shortened message (MSG carries no length
/// field). Local loopback delivery is unaffected (EV-034).
fn msg_packet(from: u32, to: u32, flags: u32, data: &[u8]) -> Option<Vec<u8>> {
    let packet = encode_msg(from, to, flags, data);
    (packet.len() <= MAX_PACKET).then_some(packet)
}

/// Start the host listener (Open CREATE). Returns false if already
/// running or bind fails (caller proceeds local-only, documented).
pub fn start_host() -> bool {
    if HOST_RUNNING.swap(true, Ordering::SeqCst) {
        // B-28: already-flagged-running with no socket (worker died
        // or a previous start failed midway) must not report
        // success — fall through and bind for real.
        if lock().socket.is_some() {
            return true;
        }
        HOST_RUNNING.store(true, Ordering::SeqCst);
    }
    // B-24: a stale discovered host from an earlier EnumSessions
    // must never leak into this hosting session (targeted_route /
    // announce_name would otherwise relay to it).
    {
        let mut g = lock();
        g.host_addr = None;
        g.discovered.clear();
    }
    // Retry briefly: a previous listener thread may still be releasing
    // the port after Close (stop is asynchronous, EV-030).
    let mut sock = None;
    for _ in 0..10 {
        match UdpSocket::bind(("0.0.0.0", UDP_PORT)) {
            Ok(s) => {
                sock = Some(s);
                break;
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    let Some(sock) = sock else {
        HOST_RUNNING.store(false, Ordering::SeqCst);
        return false;
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));
    let thread_sock = match sock.try_clone() {
        Ok(c) => c,
        Err(_) => {
            HOST_RUNNING.store(false, Ordering::SeqCst);
            return false;
        }
    };
    {
        let mut g = lock();
        g.socket = Some(sock);
    }
    let my_gen = HOST_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        host_loop(thread_sock, my_gen);
    });
    true
}

fn host_loop(sock: UdpSocket, my_gen: u64) {
    let mut buf = vec![0u8; MAX_PACKET];
    // B-28: ANNOUNCE rate limit per source (DISCOVER is smaller
    // than ANNOUNCE and its source is spoofable).
    let mut last_announce: HashMap<SocketAddr, Instant> = HashMap::new();
    while host_gen_current(my_gen, HOST_GENERATION.load(Ordering::SeqCst)) {
        let (n, addr) = match sock.recv_from(&mut buf) {
            Ok(v) => v,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            // B-28: a persistent recv error must not busy-spin.
            Err(_) => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
        };
        let Some(packet) = decode(&buf[..n]) else {
            continue;
        };
        match packet {
            Packet::Discover { app }
                if discover_matches(&app, &super::session::application_guid()) =>
            {
                let now = Instant::now();
                if !should_announce(&mut last_announce, addr, now) {
                    continue;
                }
                if let Some(blob) = super::session::current_desc_blob() {
                    let _ = sock.send_to(&encode_announce(&blob), addr);
                }
            }
            Packet::Join { name, password } => {
                // Password gate (EV-041): a password-protected
                // session drops JOINs with a wrong/missing password
                // (no player, no ACK). Checked before the re-JOIN
                // peer lookup so a forged packet cannot disturb an
                // existing peer either.
                // B-16: reject explicitly so the client gets
                // DPERR_INVALIDPASSWORD immediately, not a timeout.
                if !join_password_ok(&super::session::session_password(), &password) {
                    let _ = sock.send_to(&encode_join_reject(REJECT_WRONG_PASSWORD), addr);
                    continue;
                }
                // Re-JOIN from the same address reuses its player ID
                // instead of leaking a fresh player per retry (EV-030).
                let existing = lock()
                    .peers
                    .iter()
                    .find(|(_, a)| **a == addr)
                    .map(|(id, _)| *id);
                let id = match existing {
                    Some(id) => id,
                    None => {
                        let pname = win32_abi::ansi_decode(&name);
                        let id = super::session::add_remote_player(pname);
                        if id != 0 {
                            lock().peers.insert(id, addr);
                        }
                        id
                    }
                };
                if id != 0 {
                    // Roster includes host + all peers (bug 1.2 fix).
                    let roster: Vec<(u32, Vec<u8>)> = super::session::player_roster()
                        .into_iter()
                        .map(|(pid, n)| (pid, win32_abi::ansi_encode(&n)))
                        .collect();
                    let refs: Vec<(u32, &[u8])> =
                        roster.iter().map(|(pid, n)| (*pid, n.as_slice())).collect();
                    let _ = sock.send_to(&encode_join_ack(id, &refs), addr);
                    // B-05: tell existing peers about the new player
                    // (NAME_UPDATE inserts them on the peers' side).
                    if existing.is_none() {
                        if let Some((_, pname)) = super::session::player_roster()
                            .iter()
                            .find(|(pid, _)| *pid == id)
                            .map(|(pid, n)| (*pid, n.clone()))
                        {
                            let pkt = encode_name_update(id, &win32_abi::ansi_encode(&pname));
                            fanout_to_peers(&pkt, Some(addr));
                        }
                    }
                } else {
                    // B-16: full session / no new players.
                    let _ = sock.send_to(&encode_join_reject(REJECT_NO_NEW_PLAYERS), addr);
                }
            }
            Packet::Msg {
                from: _claimed_from,
                to,
                flags,
                data,
            } => {
                // Sender-address resolution (hunt 2026-12-12): a MSG
                // from an address that never JOINed is dropped, and
                // the queued/relayed `from` is the registered ID for
                // that address — never the packet's claimed field.
                let sender = {
                    let g = lock();
                    resolve_sender(&g.peers, addr)
                };
                if let Some(from) = sender {
                    super::session::enqueue_inbound(from, to, flags, data.clone());
                    // Relay to other peers (bug 1.1 fix): broadcast (to==0)
                    // goes to every peer except the sender; a targeted
                    // message goes only to its recipient peer.
                    let packet = encode_msg(from, to, flags, &data);
                    let targets: Vec<SocketAddr> = lock()
                        .peers
                        .iter()
                        .filter(|(pid, a)| **a != addr && (to == 0 || **pid == to))
                        .map(|(_, a)| *a)
                        .collect();
                    for t in targets {
                        let _ = sock.send_to(&packet, t);
                    }
                }
            }
            Packet::NameUpdate {
                id: _claimed_id,
                name,
            } => {
                // Same sender resolution: only a JOINed peer may rename
                // itself; a forged packet id (e.g. host id 1) from any
                // other address is ignored.
                let sender = {
                    let g = lock();
                    resolve_sender(&g.peers, addr)
                };
                if let Some(pid) = sender {
                    // B-05: relay only renames that actually applied.
                    if super::session::rename_player(pid, win32_abi::ansi_decode(&name)) {
                        fanout_to_peers(&encode_name_update(pid, &name), Some(addr));
                    }
                }
            }
            Packet::Leave { id: _claimed_id } => {
                // Sender-address resolution only (EV-034): the claimed
                // packet id is never acted on. Previously an unjoined
                // sender fell back to its claimed id, so any LAN sender
                // could evict any player (including host id 1) with one
                // forged LEAVE. A peer can only remove itself; an
                // unjoined sender removes nobody (bug 3.2 pattern,
                // completed for the by_addr==None case).
                let target = {
                    let g = lock();
                    resolve_sender(&g.peers, addr)
                };
                if let Some(target) = target {
                    super::session::remove_player(target);
                    lock().peers.remove(&target);
                    // B-05: peers drop the player too.
                    fanout_to_peers(&encode_leave(target), Some(addr));
                }
            }
            // B-05 replication packets: sender-resolved apply + relay.
            Packet::PlayerData { id: _claimed, data } => {
                if let Some(pid) = sender_id(&addr)
                    && super::session::apply_remote_player_data(pid, data.clone())
                {
                    fanout_to_peers(&encode_player_data(pid, &data), Some(addr));
                }
            }
            Packet::GroupAdd {
                id,
                parent,
                owner,
                flags,
                name,
                data,
            } => {
                if let Some(pid) = sender_id(&addr) {
                    // Relay only applied inserts, with the effective
                    // parent (a rejected/cycling claimed parent must
                    // not be fanned out for clients to apply).
                    if let Some(eff_parent) = super::session::insert_group_with_id(
                        id,
                        parent,
                        owner,
                        flags,
                        win32_abi::ansi_decode(&name),
                        data.clone(),
                        pid,
                    ) {
                        fanout_to_peers(
                            &encode_group_add(id, eff_parent, owner, flags, &name, &data),
                            Some(addr),
                        );
                    }
                }
            }
            Packet::GroupDel { id } => {
                if let Some(pid) = sender_id(&addr)
                    && super::session::remove_group_remote(id, pid).is_some()
                {
                    fanout_to_peers(&encode_group_del(id), Some(addr));
                }
            }
            Packet::GroupData { id, data } => {
                if let Some(pid) = sender_id(&addr)
                    && super::session::apply_remote_group_data(id, data.clone(), pid)
                {
                    fanout_to_peers(&encode_group_data(id, &data), Some(addr));
                }
            }
            Packet::GroupName { id, name } => {
                if let Some(pid) = sender_id(&addr)
                    && super::session::apply_remote_group_name(
                        id,
                        win32_abi::ansi_decode(&name),
                        pid,
                    )
                {
                    fanout_to_peers(&encode_group_name(id, &name), Some(addr));
                }
            }
            Packet::GroupMember { group, player, add } => {
                if let Some(pid) = sender_id(&addr)
                    && super::session::apply_remote_group_member(group, player, add, pid)
                {
                    fanout_to_peers(&encode_group_member(group, player, add), Some(addr));
                }
            }
            Packet::GroupParent { parent, group, add } => {
                if let Some(pid) = sender_id(&addr)
                    && super::session::apply_remote_group_parent(parent, group, add, pid)
                {
                    fanout_to_peers(&encode_group_parent(parent, group, add), Some(addr));
                }
            }
            Packet::GroupOwner {
                group,
                new_owner,
                old_owner: _,
            } => {
                if let Some(pid) = sender_id(&addr) {
                    let old_owner = super::session::group_owner_of(group);
                    if super::session::apply_remote_group_owner(group, new_owner, pid) {
                        fanout_to_peers(
                            &encode_group_owner(group, new_owner, old_owner),
                            Some(addr),
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

fn sender_id(addr: &SocketAddr) -> Option<u32> {
    let g = lock();
    resolve_sender(&g.peers, *addr)
}

/// Outcome of a client JOIN attempt (B-16: distinct DPERR codes
/// instead of one 3-second timeout -> CONNECTIONLOST).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinOutcome {
    Joined,
    WrongPassword,
    NoNewPlayers,
    NoSessions,
    Lost,
}

/// B-07 join-target resolution: a nonzero instance GUID must match
/// a discovered session when discovery results exist; a zero GUID
/// (or no discovery results) falls back to the first responder.
fn resolve_join_target(
    instance: &Guid,
    discovered: &HashMap<[u8; 16], SocketAddr>,
    first_host: Option<SocketAddr>,
) -> Result<SocketAddr, JoinOutcome> {
    if *instance != Guid::ZERO {
        if let Some(addr) = discovered.get(&win32_abi::guid_bytes(instance)) {
            return Ok(*addr);
        }
        if !discovered.is_empty() {
            return Err(JoinOutcome::NoSessions);
        }
    }
    first_host.ok_or(JoinOutcome::NoSessions)
}

/// Reset client transport state after a failed Open (B-16): the
/// socket, discovered host and join password must not leak into
/// the next session (transport_active()/DllCanUnloadNow pinning).
pub fn reset_transport_state() {
    HOST_RUNNING.store(false, Ordering::SeqCst);
    let mut g = lock();
    g.socket = None;
    g.host_addr = None;
    g.discovered.clear();
    g.peers.clear();
    g.join_password.clear();
}

/// Forget a peer address mapping (DestroyPlayer, EV-039): without
/// this, packets from the destroyed player's address keep resolving
/// to the dead id (phantom sender) and a re-JOIN resurrects it.
pub fn forget_peer(id: u32) {
    lock().peers.remove(&id);
}

pub fn peer_addr(id: u32) -> Option<SocketAddr> {
    lock().peers.get(&id).copied()
}

/// Tell the host this endpoint's player is gone (DestroyPlayer on a
/// joined client): without it the host keeps a ghost player until
/// Close (round-4 hunt; destroy_group already replicated GroupDel).
pub fn notify_leave(id: u32) {
    let g = lock();
    if let (Some(sock), Some(host)) = (g.socket.as_ref(), g.host_addr) {
        let _ = sock.send_to(&encode_leave(id), host);
    }
}

/// Record the password from the joining session desc (EV-041);
/// sent with the next JOIN. Cleared by stop().
pub fn set_join_password(password: &[u8]) {
    lock().join_password = password.to_vec();
}

/// True when a transport socket exists (hosting or joined) and
/// outbound payloads actually traverse the wire (EV-046/047).
pub fn transport_active() -> bool {
    lock().socket.is_some()
}

#[cfg(test)]
pub(crate) fn test_set_socket(sock: std::net::UdpSocket) {
    lock().socket = Some(sock);
}

#[cfg(test)]
pub(crate) fn test_insert_peer(id: u32, addr: std::net::SocketAddr) {
    lock().peers.insert(id, addr);
}

#[cfg(test)]
pub(crate) fn test_set_host_addr(addr: std::net::SocketAddr) {
    lock().host_addr = Some(addr);
}

#[cfg(test)]
pub(crate) fn test_has_peer(id: u32) -> bool {
    lock().peers.contains_key(&id)
}

/// Stop host listener and drop client socket state (Close).
pub fn stop() {
    HOST_RUNNING.store(false, Ordering::SeqCst);
    // Invalidate any live host worker (EV-035): it exits at its next
    // loop check instead of serving the next session's socket.
    HOST_GENERATION.fetch_add(1, Ordering::SeqCst);
    // Notify the host we left (bugs 1.8/2.4 fix) before dropping state.
    // B-17: leave_id() now returns the host-assigned ID even before
    // CreatePlayer, so LEAVE is sent whenever Joined.
    let leave_id = super::session::leave_id();
    let hosting = super::session::is_hosting();
    let mut g = lock();
    // B-17: hosting Close tells peers so they can surface
    // DPMSG_SESSIONLOST instead of sending to a dead host.
    if hosting {
        if let Some(sock) = g.socket.as_ref() {
            let pkt = encode_host_closed();
            for addr in g.peers.values() {
                let _ = sock.send_to(&pkt, *addr);
            }
        }
    }
    match (leave_id, g.socket.as_ref(), g.host_addr) {
        (id, Some(sock), Some(host)) if id != 0 => {
            let _ = sock.send_to(&encode_leave(id), host);
        }
        _ => {}
    }
    g.socket = None;
    g.host_addr = None;
    g.discovered.clear();
    g.peers.clear();
    g.join_password.clear();
}

/// Client join (Open JOIN): send JOIN to the session instance the
/// app picked (B-07), await ACK. Distinct outcomes map to distinct
/// DPERR codes in open_impl (B-16) instead of one 3 s timeout.
pub fn join_host(instance: &Guid) -> JoinOutcome {
    let (host_addr, sock_clone, join_pw) = {
        let mut g = lock();
        let host = match resolve_join_target(instance, &g.discovered, g.host_addr) {
            Ok(h) => h,
            Err(e) => return e,
        };
        if g.socket.is_none() {
            match UdpSocket::bind(("0.0.0.0", 0)) {
                Ok(s) => {
                    let _ = s.set_read_timeout(Some(Duration::from_millis(250)));
                    g.socket = Some(s);
                }
                Err(_) => return JoinOutcome::Lost,
            }
        } else {
            // B-28: a pre-existing socket may carry poll_inbound's
            // 1 ms timeout; restore the join wait cadence.
            if let Some(s) = g.socket.as_ref() {
                let _ = s.set_read_timeout(Some(Duration::from_millis(250)));
            }
        }
        g.host_addr = Some(host);
        let clone = g.socket.as_ref().and_then(|s| s.try_clone().ok());
        (host, clone, g.join_password.clone())
    };
    let Some(sock) = sock_clone else {
        return JoinOutcome::Lost;
    };
    // The JOIN name field is a placeholder: the real player name
    // does not exist yet — the local player is created by
    // CreatePlayer only after Open returns, and that call's
    // announce_name (NAME_UPDATE) corrects the name on the host.
    // Observers therefore briefly see "Guest" for a fresh joiner
    // (bug-hunt report item 3; documented in DOC-020 item 21).
    if sock
        .send_to(&encode_join_pw(b"Guest", &join_pw), host_addr)
        .is_err()
    {
        return JoinOutcome::Lost;
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut buf = vec![0u8; MAX_PACKET];
    while Instant::now() < deadline {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                // Only the chosen host may ACK our JOIN; a forged
                // JOIN_ACK from any other sender is ignored (hunt
                // 2026-12-12, same source check as poll_inbound).
                if src != host_addr {
                    continue;
                }
                match decode(&buf[..n]) {
                    Some(Packet::JoinAck { id: ack_id, roster }) => {
                        if ack_id == 0 {
                            continue;
                        }
                        // Learn host (+ existing peers) names/IDs
                        // (bug 1.2). Skip our own roster entry:
                        // CreatePlayer claims the assigned ID (B-03).
                        for (pid, pname) in roster {
                            if pid == ack_id {
                                continue;
                            }
                            super::session::insert_player_with_id(
                                pid,
                                win32_abi::ansi_decode(&pname),
                            );
                        }
                        lock().peers.insert(1, host_addr);
                        super::session::set_assigned_id(ack_id);
                        return JoinOutcome::Joined;
                    }
                    Some(Packet::JoinReject { reason }) => {
                        return match reason {
                            REJECT_WRONG_PASSWORD => JoinOutcome::WrongPassword,
                            REJECT_NO_NEW_PLAYERS => JoinOutcome::NoNewPlayers,
                            _ => JoinOutcome::Lost,
                        };
                    }
                    _ => continue,
                }
            }
            // B-28: don't busy-spin on a persistent recv error
            // while waiting out the join deadline.
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    JoinOutcome::Lost
}

/// Broadcast discovery; returns (addr, desc-blob) responders and records
/// the first responder as the join target.
pub fn discover(timeout_ms: u32, app_filter: Option<Guid>) -> Vec<(SocketAddr, Vec<u8>)> {
    // B-07: responders are keyed by session instance GUID; a fresh
    // enumeration replaces the previous map (no stale join targets).
    lock().discovered.clear();
    let budget = if timeout_ms == 0 {
        2000
    } else {
        timeout_ms.clamp(500, 10_000)
    };
    let sock = match UdpSocket::bind(("0.0.0.0", 0)) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let _ = sock.set_broadcast(true);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(100)));
    let packet = encode_discover(&app_filter.unwrap_or(Guid::ZERO));
    let _ = sock.send_to(&packet, ("255.255.255.255", UDP_PORT));
    let _ = sock.send_to(&packet, ("127.0.0.1", UDP_PORT));
    let deadline = Instant::now() + Duration::from_millis(u64::from(budget));
    let mut out: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
    let mut buf = vec![0u8; MAX_PACKET];
    while Instant::now() < deadline {
        let Ok((n, addr)) = sock.recv_from(&mut buf) else {
            continue;
        };
        let Some(Packet::Announce { blob }) = decode(&buf[..n]) else {
            continue;
        };
        // Reject malformed blobs before they can reach the callback
        // as a DPSESSIONDESC2 + C-string (EV-034).
        if !valid_announce_blob(&blob) {
            continue;
        }
        if let Some(app) = app_filter {
            // guid_application lives at byte offset 24 in DPSESSIONDESC2.
            if blob.len() < 40 || blob[24..40] != win32_abi::guid_bytes(&app) {
                continue;
            }
        }
        if out.iter().any(|(a, _)| *a == addr) {
            continue;
        }
        // B-07: guidInstance is at offset 8 in DPSESSIONDESC2.
        if blob.len() >= 24 {
            let mut key = [0u8; 16];
            key.copy_from_slice(&blob[8..24]);
            lock().discovered.insert(key, addr);
        }
        out.push((addr, blob));
        // EV-055: cap distinct responders (spoofed-source flood
        // during the discovery window must not grow memory or
        // callback spam without bound; 64 sessions is far beyond
        // any real enumeration list).
        if out.len() >= 64 {
            break;
        }
    }
    if let Some((first, _)) = out.first() {
        lock().host_addr = Some(*first);
    }
    out
}

/// Targeted-route decision (EV-035): a known peer address wins;
/// otherwise fall back to the discovered host, which relays MSG to
/// the final recipient (host_loop). A joined client only knows the
/// host's address (roster carries ids/names, no addresses), so
/// client -> non-host targeted sends previously dropped silently.
/// The host endpoint has no host_addr, so host-side routing is
/// unchanged (unknown ids still drop there).
fn targeted_route(
    to: u32,
    peers: &HashMap<u32, SocketAddr>,
    host_addr: Option<SocketAddr>,
) -> Option<SocketAddr> {
    peers.get(&to).copied().or(host_addr)
}

/// Route an outbound message to remote peers (host side: peers map;
/// client side: host player 1, or the host as relay for other
/// players). No-op when transport is inactive.
pub fn route_outbound(from: u32, to: u32, flags: u32, data: &[u8]) {
    // Oversized payloads cannot fit one datagram: drop (EV-034)
    // instead of letting the OS truncate into a corrupt message.
    let Some(packet) = msg_packet(from, to, flags, data) else {
        return;
    };
    let g = lock();
    let Some(sock) = g.socket.as_ref() else {
        return;
    };
    if to == 0 {
        for addr in g.peers.values() {
            let _ = sock.send_to(&packet, *addr);
        }
    } else if let Some(addr) = targeted_route(to, &g.peers, g.host_addr) {
        let _ = sock.send_to(&packet, addr);
    }
}

/// Tell the host this endpoint's real player name (bug 3.1 fix).
pub fn announce_name(id: u32, name: &str) {
    let packet = encode_name_update(id, name.as_bytes());
    let g = lock();
    if let (Some(sock), Some(host)) = (g.socket.as_ref(), g.host_addr) {
        let _ = sock.send_to(&packet, host);
    }
}

/// B-05 replication channel: hosting endpoints fan a packet out to
/// all peers; joined endpoints send it to the host (which applies
/// and relays). No-op without an active transport role.
pub fn replicate(packet: Vec<u8>) {
    let g = lock();
    let Some(sock) = g.socket.as_ref() else {
        return;
    };
    if super::session::is_hosting() {
        for addr in g.peers.values() {
            let _ = sock.send_to(&packet, *addr);
        }
    } else if let Some(host) = g.host_addr {
        let _ = sock.send_to(&packet, host);
    }
}

/// Send a packet to every joined peer except `except` (host relay
/// fan-out for intercepted peer packets).
pub fn fanout_to_peers(packet: &[u8], except: Option<SocketAddr>) {
    let g = lock();
    let Some(sock) = g.socket.as_ref() else {
        return;
    };
    for addr in g.peers.values() {
        if Some(*addr) != except {
            let _ = sock.send_to(packet, *addr);
        }
    }
}

/// Drain pending client-side packets into local session state
/// (messages, replication, session-lost — B-05/B-17).
pub fn poll_inbound() {
    let mut pending: Vec<Packet> = Vec::new();
    {
        let g = lock();
        let Some(sock) = g.socket.as_ref() else {
            return;
        };
        if HOST_RUNNING.load(Ordering::SeqCst) {
            return; // host thread owns receiving
        }
        let _ = sock.set_read_timeout(Some(Duration::from_millis(1)));
        let expected_host = g.host_addr;
        let mut buf = vec![0u8; MAX_PACKET];
        for _ in 0..64 {
            match sock.recv_from(&mut buf) {
                Ok((n, src)) => {
                    // Only packets from the discovered host enter the
                    // queue; with no discovered host there is no
                    // trusted source (EV-034).
                    if !source_allowed(src, expected_host) {
                        continue;
                    }
                    if let Some(packet) = decode(&buf[..n]) {
                        pending.push(packet);
                    }
                }
                Err(_) => break,
            }
        }
    }
    for packet in pending {
        match packet {
            Packet::Msg {
                from,
                to,
                flags,
                data,
            } => super::session::enqueue_inbound(from, to, flags, data),
            Packet::NameUpdate { id, name } => {
                super::session::insert_player_with_id(id, win32_abi::ansi_decode(&name))
            }
            Packet::Leave { id } => super::session::remove_player(id),
            Packet::PlayerData { id, data } => {
                super::session::apply_remote_player_data(id, data);
            }
            Packet::GroupAdd {
                id,
                parent,
                owner,
                flags,
                name,
                data,
            } => {
                let _ = super::session::insert_group_with_id(
                    id,
                    parent,
                    owner,
                    flags,
                    win32_abi::ansi_decode(&name),
                    data,
                    0,
                );
            }
            Packet::GroupDel { id } => {
                let _ = super::session::remove_group_remote(id, 0);
            }
            Packet::GroupData { id, data } => {
                super::session::apply_remote_group_data(id, data, 0);
            }
            Packet::GroupName { id, name } => {
                super::session::apply_remote_group_name(id, win32_abi::ansi_decode(&name), 0);
            }
            Packet::GroupMember { group, player, add } => {
                super::session::apply_remote_group_member(group, player, add, 0);
            }
            Packet::GroupParent { parent, group, add } => {
                super::session::apply_remote_group_parent(parent, group, add, 0);
            }
            Packet::GroupOwner {
                group, new_owner, ..
            } => {
                super::session::apply_remote_group_owner(group, new_owner, 0);
            }
            Packet::HostClosed => super::session::note_session_lost(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codec_roundtrips() {
        let m = encode_msg(2, 1, 0, b"hello");
        assert_eq!(
            decode(&m),
            Some(Packet::Msg {
                from: 2,
                to: 1,
                flags: 0,
                data: b"hello".to_vec()
            })
        );
        let j = encode_join(b"Guest");
        assert_eq!(
            decode(&j),
            Some(Packet::Join {
                name: b"Guest".to_vec(),
                password: Vec::new()
            })
        );
        let a = encode_join_ack(7, &[(1, b"Host".as_slice()), (7, b"Guest".as_slice())]);
        assert_eq!(
            decode(&a),
            Some(Packet::JoinAck {
                id: 7,
                roster: vec![(1, b"Host".to_vec()), (7, b"Guest".to_vec())]
            })
        );
        let nu = encode_name_update(7, b"RealName");
        assert_eq!(
            decode(&nu),
            Some(Packet::NameUpdate {
                id: 7,
                name: b"RealName".to_vec()
            })
        );
        // Truncated roster entry is rejected, not partially applied.
        let mut bad = encode_join_ack(7, &[(1, b"Host".as_slice())]);
        bad.truncate(bad.len() - 2);
        assert_eq!(decode(&bad), None);
        let d = encode_discover(&Guid::ZERO);
        assert!(matches!(decode(&d), Some(Packet::Discover { .. })));
    }

    #[test]
    fn join_password_wire_and_gate() {
        // EV-041: password rides as trailing u16-len field; old
        // packets (no trailing field) decode with empty password.
        match decode(&encode_join_pw(b"Guest", b"s3cret")) {
            Some(Packet::Join { name, password }) => {
                assert_eq!(name, b"Guest");
                assert_eq!(password, b"s3cret");
            }
            other => panic!("expected Join+pw, got {other:?}"),
        }
        // Old-format packet: header + name only.
        let mut old = header(T_JOIN);
        old.extend_from_slice(&5u16.to_le_bytes());
        old.extend_from_slice(b"Guest");
        match decode(&old) {
            Some(Packet::Join { name, password }) => {
                assert_eq!(name, b"Guest");
                assert!(password.is_empty());
            }
            other => panic!("expected old Join, got {other:?}"),
        }
        // Truncated password field is rejected.
        let mut trunc = encode_join_pw(b"Guest", b"s3cret");
        trunc.truncate(trunc.len() - 2);
        assert_eq!(decode(&trunc), None);
        // Gate: empty expected = open; otherwise exact match.
        assert!(join_password_ok(b"", b""));
        assert!(join_password_ok(b"", b"anything"));
        assert!(join_password_ok(b"s3cret", b"s3cret"));
        assert!(!join_password_ok(b"s3cret", b"wrong"));
        assert!(!join_password_ok(b"s3cret", b""));
    }

    #[test]
    fn codec_caps_oversized_names_instead_of_wrapping_u16() {
        // Hunt 2026-12-12: name.len() as u16 wrapped at 65536, so the
        // length field disagreed with the payload actually written.
        let big = vec![b'A'; 70_000];
        match decode(&encode_join(&big)) {
            Some(Packet::Join { name, .. }) => {
                assert_eq!(name.len(), u16::MAX as usize);
                assert!(name.iter().all(|b| *b == b'A'));
            }
            other => panic!("expected capped Join, got {other:?}"),
        }
        match decode(&encode_name_update(7, &big)) {
            Some(Packet::NameUpdate { id, name }) => {
                assert_eq!(id, 7);
                assert_eq!(name.len(), u16::MAX as usize);
            }
            other => panic!("expected capped NameUpdate, got {other:?}"),
        }
        match decode(&encode_join_ack(7, &[(1, big.as_slice())])) {
            Some(Packet::JoinAck { id, roster }) => {
                assert_eq!(id, 7);
                assert_eq!(roster.len(), 1);
                assert_eq!(roster[0].1.len(), u16::MAX as usize);
            }
            other => panic!("expected capped JoinAck, got {other:?}"),
        }
    }

    #[test]
    fn sender_resolution_uses_registered_peer_not_claimed_id() {
        // Hunt 2026-12-12: host MSG/NAME_UPDATE acted on the claimed
        // packet id from any sender. Resolution must come from the
        // JOIN-registered address mapping only.
        use std::net::SocketAddr;
        let peer: SocketAddr = "127.0.0.1:50001".parse().unwrap();
        let other: SocketAddr = "127.0.0.1:50002".parse().unwrap();
        let peers: HashMap<u32, SocketAddr> = HashMap::from([(2, peer)]);
        assert_eq!(resolve_sender(&peers, peer), Some(2));
        assert_eq!(resolve_sender(&peers, other), None);
        assert_eq!(resolve_sender(&HashMap::new(), peer), None);
    }

    #[test]
    fn discover_matches_wildcard_and_exact_app_only() {
        // Hunt 2026-12-12: host ANNOUNCE done for any DISCOVER.
        let app = Guid::new(
            0x1234_5678,
            0x9abc,
            0xdef0,
            [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88],
        );
        let mine = win32_abi::guid_bytes(&app);
        assert!(discover_matches(&[0u8; 16], &app)); // wildcard
        assert!(discover_matches(&mine, &app)); // exact match
        assert!(!discover_matches(&mine, &Guid::ZERO)); // different app
        assert!(discover_matches(&[0u8; 16], &Guid::ZERO)); // both wildcard
    }

    #[test]
    fn entity_data_packet_limits_include_framing() {
        assert_eq!(MAX_ENTITY_DATA + 9, MAX_PACKET);
        assert!(group_add_fits_packet(0, MAX_PACKET - 25));
        assert!(!group_add_fits_packet(0, MAX_PACKET - 24));
        assert!(!group_add_fits_packet(1, MAX_PACKET - 25));
        assert!(!group_add_fits_packet(0, u16::MAX as usize + 1));
    }

    #[test]
    fn announce_rate_limit_state_is_bounded_and_expires() {
        let now = Instant::now();
        let mut last_announce = HashMap::new();
        let addr = SocketAddr::from(([127, 0, 0, 1], 1000));

        assert!(should_announce(&mut last_announce, addr, now));
        assert!(!should_announce(
            &mut last_announce,
            addr,
            now + Duration::from_millis(100)
        ));

        for port in 1001..(1000 + MAX_ANNOUNCE_RATE_ENTRIES as u16) {
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            assert!(should_announce(&mut last_announce, addr, now));
        }
        assert_eq!(last_announce.len(), MAX_ANNOUNCE_RATE_ENTRIES);

        let new_addr = SocketAddr::from(([127, 0, 0, 1], 5000));
        assert!(!should_announce(
            &mut last_announce,
            new_addr,
            now + Duration::from_millis(100)
        ));
        assert_eq!(last_announce.len(), MAX_ANNOUNCE_RATE_ENTRIES);

        assert!(should_announce(
            &mut last_announce,
            new_addr,
            now + ANNOUNCE_RATE_WINDOW
        ));
        assert_eq!(last_announce.len(), 1);
    }

    #[test]
    fn announce_blob_validation_requires_desc_and_nul_name() {
        // Hunt 2026-12-12 (EV-034): short / unterminated ANNOUNCE
        // blobs reached the EnumSessions callback as DPSESSIONDESC2
        // + C-string, reading past the allocation.
        assert!(!valid_announce_blob(&[]));
        assert!(!valid_announce_blob(&[0u8; 79]));
        assert!(!valid_announce_blob(&[0u8; 80])); // desc only, no name NUL
        let mut no_nul = vec![0u8; 80];
        no_nul.extend_from_slice(b"Room");
        assert!(!valid_announce_blob(&no_nul));
        assert!(valid_announce_blob(&[0u8; 81])); // empty name: lone NUL
        let mut good = vec![0u8; 80];
        good.extend_from_slice(b"Room\0");
        assert!(valid_announce_blob(&good));
    }

    #[test]
    fn client_source_gate_accepts_only_discovered_host() {
        // Hunt 2026-12-12 (EV-034): with no discovered host, any
        // sender fed the client inbound queue.
        use std::net::SocketAddr;
        let host: SocketAddr = "127.0.0.1:47747".parse().unwrap();
        let other: SocketAddr = "127.0.0.1:50002".parse().unwrap();
        assert!(source_allowed(host, Some(host)));
        assert!(!source_allowed(other, Some(host)));
        assert!(!source_allowed(host, None));
        assert!(!source_allowed(other, None));
    }

    #[test]
    fn leave_from_unjoined_sender_targets_nobody() {
        // Hunt 2026-12-12 (EV-034): forged LEAVE acted on the claimed
        // packet id when the sender had never JOINed (by_addr fallback),
        // evicting arbitrary players including host id 1.
        use std::net::SocketAddr;
        let peer: SocketAddr = "127.0.0.1:50001".parse().unwrap();
        let stranger: SocketAddr = "127.0.0.1:50009".parse().unwrap();
        let peers: HashMap<u32, SocketAddr> = HashMap::from([(1, host_loopback()), (2, peer)]);
        fn host_loopback() -> SocketAddr {
            "127.0.0.1:47747".parse().unwrap()
        }
        // The LEAVE handler resolves via the sender address only.
        assert_eq!(resolve_sender(&peers, peer), Some(2));
        assert_eq!(resolve_sender(&peers, stranger), None);
    }

    #[test]
    fn msg_packet_drops_oversized_payloads() {
        // Hunt 2026-12-12 (EV-034): a >MAX_PACKET MSG was sent anyway;
        // the peer then decoded an OS-truncated datagram as if whole.
        let fits = vec![b'x'; MAX_PACKET - 17];
        assert!(msg_packet(1, 2, 0, &fits).is_some());
        let too_big = vec![b'x'; MAX_PACKET];
        assert!(msg_packet(1, 2, 0, &too_big).is_none());
        let small = msg_packet(1, 2, 0, b"hi").unwrap();
        assert!(matches!(
            decode(&small),
            Some(Packet::Msg { ref data, .. }) if data == b"hi"
        ));
    }

    #[test]
    fn host_generation_gates_worker_lifetime() {
        // EV-035 (F3): a worker serves only while its generation is
        // current; stop()/respawn bumps the generation and the old
        // worker exits instead of coexisting with the new listener.
        assert!(host_gen_current(7, 7));
        assert!(!host_gen_current(7, 8));
        assert!(!host_gen_current(7, 0));
    }

    #[test]
    fn targeted_route_relays_via_host_for_unknown_peers() {
        // EV-035 (F2): joined clients know only the host address;
        // targeted sends to other clients fall back to the host,
        // which relays. Host endpoint (no host_addr) still drops
        // unknown ids.
        use std::net::SocketAddr;
        let host: SocketAddr = "127.0.0.1:47747".parse().unwrap();
        let peer2: SocketAddr = "127.0.0.1:50001".parse().unwrap();
        let peers: HashMap<u32, SocketAddr> = HashMap::from([(1, host), (2, peer2)]);
        assert_eq!(targeted_route(2, &peers, Some(host)), Some(peer2));
        assert_eq!(targeted_route(1, &peers, Some(host)), Some(host));
        assert_eq!(targeted_route(9, &peers, Some(host)), Some(host)); // relay
        assert_eq!(targeted_route(9, &peers, None), None); // host side
        assert_eq!(targeted_route(9, &HashMap::new(), None), None);
    }

    #[test]
    fn decode_never_panics_on_any_truncation() {
        // EV-036: every truncation of every packet type must be
        // handled (Some or None) without panicking — decode is the
        // first thing remote bytes touch.
        let packets = [
            encode_discover(&Guid::ZERO),
            encode_announce(&[7u8; 90]),
            encode_join(b"Guest"),
            encode_join_ack(7, &[(1, b"Host".as_slice()), (7, b"Guest".as_slice())]),
            encode_name_update(7, b"RealName"),
            encode_msg(2, 1, 3, b"hello world"),
            encode_leave(2),
        ];
        for p in &packets {
            for cut in 0..=p.len() {
                let _ = decode(&p[..cut]); // must not panic
            }
            // Single-byte corruption sweep on the header bytes too.
            for i in 0..p.len().min(12) {
                let mut m = p.clone();
                m[i] ^= 0xFF;
                let _ = decode(&m); // must not panic
            }
        }
    }

    #[test]
    fn decode_survives_deterministic_mutation_fuzz() {
        // EV-037 (REQ-SEC-005): seeded xorshift mutation fuzz over
        // decode — random buffers and bit-flipped valid packets must
        // never panic. Deterministic (fixed seed), runs in CI.
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let seeds: Vec<Vec<u8>> = vec![
            encode_discover(&Guid::ZERO),
            encode_announce(&[1u8; 100]),
            encode_join(b"Guest"),
            encode_join_ack(7, &[(1, b"Host".as_slice()), (7, b"Guest".as_slice())]),
            encode_name_update(7, b"RealName"),
            encode_msg(2, 1, 0, b"payload"),
            encode_leave(2),
        ];
        for _ in 0..20_000 {
            let mut buf = seeds[(next() as usize) % seeds.len()].clone();
            // Random mutations: flips, inserts (via extend), truncations.
            let flips = 1 + (next() % 4) as usize;
            for _ in 0..flips {
                if buf.is_empty() {
                    break;
                }
                let i = (next() as usize) % buf.len();
                buf[i] ^= (next() % 256) as u8;
            }
            if next() % 3 == 0 && buf.len() > 1 {
                let cut = (next() as usize) % buf.len();
                buf.truncate(cut);
            }
            let _ = decode(&buf); // must not panic
        }
        // Pure random garbage with valid magic (reaches deep paths).
        for _ in 0..5_000 {
            let len = (next() % 64) as usize;
            let mut buf = vec![0u8; 5 + len];
            buf[..4].copy_from_slice(b"DPX1");
            buf[4] = (next() % 8) as u8;
            for b in &mut buf[5..] {
                *b = next() as u8;
            }
            let _ = decode(&buf); // must not panic
        }
    }

    #[test]
    fn codec_rejects_garbage() {
        assert_eq!(decode(b"XXXX\x01"), None);
        assert_eq!(decode(b"DPX1\x63"), None);
        assert_eq!(decode(b"DP"), None);
        let trunc = &encode_msg(1, 2, 3, b"data")[..8];
        assert_eq!(decode(trunc), None);
    }
}
