//! Session/player lifecycle for the singleton DirectPlay object (DOC-005 §3–4).
//!
//! Local-only semantics: no networking yet (Phase 11 transport). Open
//! records session state locally; JOIN creates a local placeholder host
//! player so enumeration behaves sanely. All state lives behind one
//! mutex; callbacks are invoked only after releasing it (REQ-SEC-006).

use std::collections::BTreeMap;
use std::ffi::c_void;

use dplay_types::{DpName, DpSessionDesc2, Guid, HResult, guids, hresults};
use win32_abi::{ansi_decode, ansi_encode, append_chunk, catch_ffi, read_u32, write_u32};

// Header constants (dplay.h, ReactOS/Wine transcription cross-checked
// 2026-12-12 for the bug-hunt fixes; values cited per item below).
pub const DPSESSION_NEWPLAYERSDISABLED: u32 = 0x0000_0001;
pub const DPSESSION_JOINDISABLED: u32 = 0x0000_0020;
pub const DPSESSION_PASSWORDREQUIRED: u32 = 0x0000_0400;
pub const DPPLAYER_LOCAL: u32 = 0x0000_0008; // == DPENUMPLAYERS_LOCAL / DPGROUP_LOCAL
pub const DPENUMPLAYERS_LOCAL: u32 = 0x0000_0008;
pub const DPENUMPLAYERS_REMOTE: u32 = 0x0000_0010;
pub const DPENUMPLAYERS_GROUP: u32 = 0x0000_0020;
pub const DPENUMSESSIONS_AVAILABLE: u32 = 0x0000_0001;
pub const DPENUMSESSIONS_ALL: u32 = 0x0000_0002;
pub const DPENUMSESSIONS_ASYNC: u32 = 0x0000_0010;
pub const DPENUMSESSIONS_STOPASYNC: u32 = 0x0000_0020;
pub const DPENUMSESSIONS_PASSWORDREQUIRED: u32 = 0x0000_0040;
pub const DPESC_TIMEDOUT: u32 = 0x0000_0001;
pub const DPPLAYERTYPE_GROUP: u32 = 0x0000_0000;
pub const DPPLAYERTYPE_PLAYER: u32 = 0x0000_0001;
pub const DPRECEIVE_TOPLAYER: u32 = 0x0000_0002;
pub const DPRECEIVE_FROMPLAYER: u32 = 0x0000_0004;
pub const DPRECEIVE_PEEK: u32 = 0x0000_0008;
pub const DPID_SYSMSG: u32 = 0;
pub const DPSYS_CREATEPLAYERORGROUP: u32 = 0x0003;
pub const DPSYS_DESTROYPLAYERORGROUP: u32 = 0x0005;
pub const DPSYS_ADDPLAYERTOGROUP: u32 = 0x0007;
pub const DPSYS_DELETEPLAYERFROMGROUP: u32 = 0x0021;
pub const DPSYS_SESSIONLOST: u32 = 0x0031;
pub const DPSYS_SETPLAYERORGROUPDATA: u32 = 0x0102;
pub const DPSYS_SETPLAYERORGROUPNAME: u32 = 0x0103;
pub const DPSYS_ADDGROUPTOGROUP: u32 = 0x0105;
pub const DPSYS_DELETEGROUPFROMGROUP: u32 = 0x0106;
pub const DPSYS_CHAT: u32 = 0x0109;
pub const DPSYS_SETGROUPOWNER: u32 = 0x010A;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Idle,
    Hosting,
    Joined,
    Closed,
}

pub struct PlayerInfo {
    pub name: String,
    pub data: Vec<u8>,
    pub flags: u32,
    pub account: Vec<u8>,
    /// B-02: created on this endpoint (CreatePlayer) vs learned
    /// remotely (JOIN roster / host-side joins). Drives delivery
    /// decisions, enum local/remote filters and Send validation.
    pub local: bool,
    /// B-10: application event handle from CreatePlayer (0 = none),
    /// signalled when a message is queued for this player.
    pub event: usize,
}

pub struct GroupInfo {
    pub name: String,
    pub data: Vec<u8>,
    pub parent: u32,
    pub members: std::collections::BTreeSet<u32>,
    pub owner: u32,
    pub flags: u32,
    pub connection: Vec<u8>,
}

pub struct Msg {
    pub id: u32,
    pub from: u32,
    pub to: u32,
    pub flags: u32,
    /// SendEx priority (B-08: CancelPriority ranges over this).
    pub priority: u32,
    pub data: Vec<u8>,
}

/// EV-055 (bug hunt): inbound-queue bounds. Previously the queue
/// grew without bound — a flooding peer (or a local Send loop)
/// whose messages the app never Receives could OOM the endpoint.
/// Count cap matches the GetMessageQueue-reported maximum (65535,
/// catalogue); the byte cap is a COMPATIBILITY-DECISION safety
/// bound (oracle internal byte limit unmeasured).
pub const MAX_QUEUE_MSGS: usize = 65535;
pub const MAX_QUEUE_BYTES: usize = 64 * 1024 * 1024;

/// Bug hunt 2: remote-entity bounds. Remote names are capped at
/// the same 4096 bytes as local read_cstr, and remote creation of
/// players/groups stops at a generous absolute entity cap (local
/// creation is the app's own process and stays uncapped beyond
/// dwMaxPlayers).
pub const MAX_REMOTE_NAME_BYTES: usize = 4096;
pub const MAX_REMOTE_ENTITIES: usize = 4096;

pub struct SessionInner {
    pub state: SessionState,
    pub players: BTreeMap<u32, PlayerInfo>,
    pub groups: BTreeMap<u32, GroupInfo>,
    pub queue: std::collections::VecDeque<Msg>,
    /// Running sum of `queue` payload lengths (EV-055); updated on
    /// every push/remove/clear so the byte cap check is O(1).
    pub queued_bytes: usize,
    pub next_msg_id: u32,
    pub connection_blob: Vec<u8>,
    pub session_started: bool,
    pub session_name: String,
    pub password: String,
    pub session_guid: Guid,
    pub application_guid: Guid,
    pub max_players: u32,
    pub flags: u32,
    /// B-03: player ID assigned by the host in JOIN_ACK for this
    /// endpoint's first local CreatePlayer.
    pub assigned_player_id: Option<u32>,
}

impl SessionInner {
    pub fn new() -> Self {
        Self {
            state: SessionState::Idle,
            players: BTreeMap::new(),
            groups: BTreeMap::new(),
            queue: std::collections::VecDeque::new(),
            queued_bytes: 0,
            next_msg_id: 1,
            connection_blob: Vec::new(),
            session_started: false,
            session_name: String::new(),
            password: String::new(),
            session_guid: Guid::ZERO,
            application_guid: Guid::ZERO,
            max_players: 0,
            flags: 0,
            assigned_player_id: None,
        }
    }
    fn reset(&mut self, state: SessionState) {
        self.state = state;
        self.players.clear();
        self.groups.clear();
        self.queue.clear();
        self.queued_bytes = 0;
        self.next_msg_id = 1;
        self.connection_blob.clear();
        self.session_started = false;
        self.session_name.clear();
        self.password.clear();
        self.session_guid = Guid::ZERO;
        self.application_guid = Guid::ZERO;
        self.max_players = 0;
        self.flags = 0;
        self.assigned_player_id = None;
    }
    fn alloc_id(&self) -> u32 {
        self.alloc_id_bounded(u32::MAX)
    }

    /// Lowest free positive ID up to `max_id`, or 0 (the sentinel)
    /// when exhausted. EV-045 (RISK-012): previously exhaustion
    /// panicked via expect() — contained by catch_ffi as a generic
    /// failure, with silent wrap to the DPID_ALLPLAYERS sentinel
    /// avoided only by that panic. Callers must treat 0 as
    /// allocation failure (all three do).
    fn alloc_id_bounded(&self, max_id: u32) -> u32 {
        // B-03: while Hosting and the host's own player (id 1) does
        // not exist yet, id 1 is reserved for it — a JOIN arriving
        // before the host's CreatePlayer must not take id 1 (joined
        // clients hard-code the host as player 1 from the roster).
        let mut id = if self.state == SessionState::Hosting
            && !self.players.contains_key(&1)
            && !self.groups.contains_key(&1)
        {
            2
        } else {
            1
        };
        loop {
            if id > max_id {
                return 0;
            }
            if !self.players.contains_key(&id) && !self.groups.contains_key(&id) {
                return id;
            }
            match id.checked_add(1) {
                Some(n) => id = n,
                None => return 0,
            }
        }
    }
}

impl Default for SessionInner {
    fn default() -> Self {
        Self::new()
    }
}

fn with_session<R>(f: impl FnOnce(&mut SessionInner) -> R) -> R {
    let mut guard = super::object()
        .session
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

/// Bounded C-string read (max 4096 bytes), CP1252-decoded (B-14).
/// # Safety: `ptr` must be null or point to a readable NUL-terminated string.
pub(crate) unsafe fn read_cstr(ptr: *const u8) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut bytes = Vec::new();
    for i in 0..4096usize {
        let b = unsafe { *ptr.add(i) };
        if b == 0 {
            break;
        }
        bytes.push(b);
    }
    ansi_decode(&bytes)
}

/// B-02 delivery predicate: is any *local* player a recipient of a
/// message to `to`? Broadcast (0) reaches local players other than
/// the sender; a pending assigned ID (B-03, before CreatePlayer)
/// also counts as local.
fn is_local_recipient(s: &SessionInner, from: u32, to: u32) -> bool {
    if to == 0 {
        return s.players.iter().any(|(id, p)| p.local && *id != from)
            || s.assigned_player_id.is_some_and(|a| a != from);
    }
    if s.assigned_player_id == Some(to) {
        return true;
    }
    if s.players.get(&to).is_some_and(|p| p.local) {
        return true;
    }
    s.groups.get(&to).is_some_and(|g| {
        g.members
            .iter()
            .any(|m| s.players.get(m).is_some_and(|p| p.local))
            || s.assigned_player_id.is_some_and(|a| g.members.contains(&a))
    })
}

/// Local player IDs that should wake for a message to `to`.
fn local_recipients(s: &SessionInner, from: u32, to: u32) -> Vec<u32> {
    if to == 0 {
        let mut v: Vec<u32> = s
            .players
            .iter()
            .filter(|(id, p)| p.local && **id != from)
            .map(|(id, _)| *id)
            .collect();
        if let Some(a) = s.assigned_player_id {
            if a != from && !v.contains(&a) {
                v.push(a);
            }
        }
        return v;
    }
    if s.players.get(&to).is_some_and(|p| p.local) {
        return vec![to];
    }
    if s.assigned_player_id == Some(to) {
        return vec![to];
    }
    match s.groups.get(&to) {
        Some(g) => g
            .members
            .iter()
            .copied()
            .filter(|m| {
                s.players.get(m).is_some_and(|p| p.local) || s.assigned_player_id == Some(*m)
            })
            .collect(),
        None => Vec::new(),
    }
}

/// B-10: signal CreatePlayer event handles for queued deliveries.
fn signal_player_events(ids: &[u32]) {
    if ids.is_empty() {
        return;
    }
    let handles: Vec<usize> = with_session(|s| {
        ids.iter()
            .filter_map(|id| s.players.get(id).map(|p| p.event))
            .filter(|h| *h != 0)
            .collect()
    });
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetEvent(handle: *mut c_void) -> i32;
        }
        for h in handles {
            unsafe { SetEvent(h as *mut c_void) };
        }
    }
    #[cfg(not(windows))]
    let _ = handles;
}

unsafe fn name_from_dpname(ptr: *const DpName) -> String {
    if ptr.is_null() {
        return "Player".to_string();
    }
    let short = unsafe { (*ptr).short_name as *const u8 };
    if short.is_null() {
        "Player".to_string()
    } else {
        let s = unsafe { read_cstr(short) };
        if s.is_empty() {
            "Player".to_string()
        } else {
            s
        }
    }
}

pub unsafe extern "system" fn close(_this: *mut c_void) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { close_impl(_this) })
}

unsafe fn close_impl(_this: *mut c_void) -> u32 {
    super::transport::stop();
    with_session(|s| s.reset(SessionState::Closed));
    HResult::S_OK.0
}

pub unsafe extern "system" fn initialize(_this: *mut c_void, _guid: *const Guid) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { initialize_impl(_this, _guid) })
}

unsafe fn initialize_impl(_this: *mut c_void, _guid: *const Guid) -> u32 {
    HResult::S_OK.0
}

/// dwMaxPlayers contract (BUG_REPORT B1): 0 means unlimited.
fn can_add_player(s: &SessionInner) -> bool {
    s.max_players == 0 || (s.players.len() as u32) < s.max_players
}

/// Remote joins must leave capacity for the host's first local player.
/// Open(CREATE) starts accepting JOINs before the application calls
/// CreatePlayer, so counting only players already in the map can let a
/// remote client consume the host's final slot.
fn can_add_remote_player(s: &SessionInner) -> bool {
    if s.max_players == 0 {
        return true;
    }
    let host_slot_reserved =
        usize::from(s.state == SessionState::Hosting && !s.players.contains_key(&1));
    s.players.len().saturating_add(host_slot_reserved) < s.max_players as usize
}

/// Remove a player id from every group's membership set (BUG_REPORT B2).
fn scrub_player_from_groups(s: &mut SessionInner, id: u32) {
    for g in s.groups.values_mut() {
        g.members.remove(&id);
    }
}

pub unsafe extern "system" fn create_player(
    _this: *mut c_void,
    out_id: *mut u32,
    name: *mut DpName,
    _event: *mut c_void,
    _data: *mut c_void,
    _data_size: u32,
    flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe {
        create_player_impl(_this, out_id, name, _event, _data, _data_size, flags)
    })
}

unsafe fn create_player_impl(
    _this: *mut c_void,
    out_id: *mut u32,
    name: *mut DpName,
    event: *mut c_void,
    data: *mut c_void,
    data_size: u32,
    flags: u32,
) -> u32 {
    if out_id.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    // B-10: lpData/hEvent were dropped. Copy the data (bounded by
    // copy_in) and retain the event handle for signalling.
    let Some(player_data) = copy_in(data, data_size) else {
        return HResult::E_INVALIDARG.0;
    };
    let player_name = unsafe { name_from_dpname(name) };
    let account = ansi_encode(&player_name);
    let wire_name = player_name.clone();
    let result = with_session(|s| {
        // EV-036: same seeding class as the EV-033 Send guard —
        // CreatePlayer outside Hosting/Joined created a player that
        // survived into the next Open (Open does not clear players).
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return Err(hresults::DPERR_UNINITIALIZED.0);
        }
        if !can_add_player(s) {
            return Err(hresults::DPERR_CANTCREATEPLAYER.0);
        }
        // B-03: host-reserved id 1 first on the host; otherwise the
        // host-assigned JOIN_ACK id (never local allocation drift);
        // otherwise lowest-free.
        let id = if s.state == SessionState::Hosting
            && !s.players.contains_key(&1)
            && !s.groups.contains_key(&1)
        {
            1
        } else if let Some(a) = s
            .assigned_player_id
            .filter(|a| !s.players.contains_key(a) && !s.groups.contains_key(a))
        {
            a
        } else {
            s.alloc_id()
        };
        s.assigned_player_id = None;
        if id == 0 {
            return Err(hresults::DPERR_CANTCREATEPLAYER.0);
        }
        s.players.insert(
            id,
            PlayerInfo {
                name: player_name,
                data: player_data,
                flags,
                account,
                local: true,
                event: event as usize,
            },
        );
        Ok(id)
    });
    match result {
        Ok(id) => {
            // Joined clients announce their real player name to the host
            // (reference bug 3.1: local name lost on join).
            super::transport::announce_name(id, &wire_name);
            unsafe { write_u32(out_id, id) };
            HResult::S_OK.0
        }
        Err(hr) => hr,
    }
}

pub unsafe extern "system" fn destroy_player(_this: *mut c_void, id: u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { destroy_player_impl(_this, id) })
}

unsafe fn destroy_player_impl(_this: *mut c_void, id: u32) -> u32 {
    let removed = with_session(|s| {
        let state = s.state;
        s.players.remove(&id).map(|p| {
            scrub_player_from_groups(s, id);
            (p.local, state)
        })
    });
    match removed {
        Some((was_local, state)) => {
            // EV-039: also forget the transport peer mapping (the LEAVE
            // path already did). Without this, packets from the
            // destroyed player's address keep resolving to the dead id
            // (phantom sender) and a re-JOIN resurrects the dead id.
            let peer = super::transport::peer_addr(id);
            super::transport::forget_peer(id);
            // Round-4 hunt: propagate the destroy. A joined client's
            // local DestroyPlayer never told the host (ghost player
            // until Close), and a host-side destroy never told the
            // other peers. destroy_group already replicated GroupDel.
            if state == SessionState::Joined && was_local {
                super::transport::notify_leave(id);
            } else if state == SessionState::Hosting {
                if let Some(except) = peer {
                    super::transport::fanout_to_peers(
                        &super::transport::encode_leave(id),
                        Some(except),
                    );
                }
            }
            HResult::S_OK.0
        }
        None => hresults::DPERR_INVALIDPLAYER.0,
    }
}

type EnumPlayersCb = unsafe extern "system" fn(u32, u32, *const DpName, u32, *mut c_void) -> i32;

pub unsafe extern "system" fn enum_players(
    _this: *mut c_void,
    _guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { enum_players_impl(_this, _guid, callback, ctx, _flags) })
}

unsafe fn enum_players_impl(
    _this: *mut c_void,
    _guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    if callback.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    // B-09: report DPPLAYERTYPE_PLAYER (1), stored flags OR'd with
    // DPPLAYER_LOCAL for local players, and honour the
    // DPENUMPLAYERS_LOCAL/REMOTE filter bits (both set or neither
    // = all; SESSION/SERVERPLAYER/SPECTATOR/OWNER bits do not
    // narrow the local/remote dimension).
    let want_local = flags & DPENUMPLAYERS_LOCAL != 0;
    let want_remote = flags & DPENUMPLAYERS_REMOTE != 0;
    let snapshot: Vec<(u32, String, u32, u32)> = with_session(|s| {
        let mut rows: Vec<(u32, String, u32, u32)> = s
            .players
            .iter()
            .filter(|(_, p)| {
                (want_local == want_remote) || (want_local && p.local) || (want_remote && !p.local)
            })
            .map(|(id, p)| {
                (
                    *id,
                    p.name.clone(),
                    DPPLAYERTYPE_PLAYER,
                    p.flags | if p.local { DPPLAYER_LOCAL } else { 0 },
                )
            })
            .collect();
        // Round-4 hunt: DPENUMPLAYERS_GROUP enumerates groups too
        // (type DPPLAYERTYPE_GROUP); previously groups were silently
        // omitted from EnumPlayers regardless of the flag.
        if flags & DPENUMPLAYERS_GROUP != 0 {
            rows.extend(s.groups.iter().map(|(id, g)| group_snapshot_row(s, *id, g)));
        }
        rows
    });
    let cb: EnumPlayersCb = unsafe { std::mem::transmute_copy(&callback) };
    for (id, pname, ptype, pflags) in snapshot {
        let cname = std::ffi::CString::new(ansi_encode(&pname))
            .unwrap_or_else(|_| std::ffi::CString::new("Player").unwrap());
        let dpname = DpName {
            dw_size: 16,
            dw_flags: 0,
            short_name: cname.as_ptr() as *mut u8,
            long_name: cname.as_ptr() as *mut u8,
        };
        let cont = unsafe { cb(id, ptype, &dpname, pflags, ctx) };
        if cont == 0 {
            break;
        }
    }
    HResult::S_OK.0
}

pub unsafe extern "system" fn get_player_name(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_player_name_impl(_this, id, data, size) })
}

unsafe fn get_player_name_impl(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let found = with_session(|s| s.players.get(&id).map(|p| p.name.clone()));
    let Some(pname) = found else {
        return hresults::DPERR_INVALIDPLAYER.0;
    };
    // B-25: one shared writer (was a duplicate implementation with
    // hard-coded 32-bit pointer offsets at 8/12).
    unsafe { write_dpname(data, size, &pname) }
}

/// Snapshot a caller DPSESSIONDESC2. B-23: dwSize is validated
/// before any field read (a v1-sized or truncated struct must not
/// be over-read). Returns None on a bad size.
fn snapshot_desc(desc: *const DpSessionDesc2) -> Option<(Guid, Guid, u32, u32, String, String)> {
    let dw_size = unsafe { std::ptr::read_unaligned(desc as *const u32) };
    if dw_size < 80 {
        return None;
    }
    let d = unsafe { &*desc };
    let name = if d.session_name.is_null() {
        String::new()
    } else {
        unsafe { read_cstr(d.session_name as *const u8) }
    };
    let password = if d.password.is_null() {
        String::new()
    } else {
        unsafe { read_cstr(d.password as *const u8) }
    };
    Some((
        d.guid_instance,
        d.guid_application,
        d.dw_max_players,
        d.dw_flags,
        name,
        password,
    ))
}

/// Session flags actually stored: the desc's DPSESSION_* flags,
/// with PASSWORDREQUIRED derived from a set password (B-04).
fn stored_session_flags(desc_flags: u32, password: &str) -> u32 {
    if password.is_empty() {
        desc_flags
    } else {
        desc_flags | DPSESSION_PASSWORDREQUIRED
    }
}

fn put_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn get_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

/// Build an 80-byte DPSESSIONDESC2 + inline name blob at fixed
/// 32-bit ABI offsets (B-25: correct on any host pointer width;
/// the name pointer field holds this buffer's own address+80).
fn build_desc_blob(
    inst: &Guid,
    app: &Guid,
    flags: u32,
    maxp: u32,
    cur: u32,
    name: &str,
) -> Vec<u8> {
    let nameb = ansi_encode(name);
    let mut blob = vec![0u8; 80 + nameb.len() + 1];
    put_u32(&mut blob, 0, 80);
    put_u32(&mut blob, 4, flags);
    blob[8..24].copy_from_slice(&win32_abi::guid_bytes(inst));
    blob[24..40].copy_from_slice(&win32_abi::guid_bytes(app));
    put_u32(&mut blob, 40, maxp);
    put_u32(&mut blob, 44, cur);
    blob[80..80 + nameb.len()].copy_from_slice(&nameb);
    let name_addr = (blob.as_ptr() as usize + 80) as u32;
    put_u32(&mut blob, 48, name_addr);
    blob
}

pub unsafe extern "system" fn set_session_desc(
    _this: *mut c_void,
    desc: *mut c_void,
    flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { set_session_desc_impl(_this, desc, flags) })
}

unsafe fn set_session_desc_impl(_this: *mut c_void, desc: *mut c_void, _flags: u32) -> u32 {
    if desc.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let Some((inst, app, maxp, dflags, pname, password)) =
        snapshot_desc(desc as *const DpSessionDesc2)
    else {
        return hresults::DPERR_INVALIDPARAMS.0;
    };
    // B-23: only the host may rewrite the session description; a
    // joined client's desc is authoritative from the host.
    if with_session(|s| s.state == SessionState::Joined) {
        return hresults::DPERR_ACCESSDENIED.0;
    }
    let sflags = stored_session_flags(dflags, &password);
    with_session(|s| {
        s.session_guid = inst;
        s.application_guid = app;
        s.max_players = maxp;
        s.session_name = pname;
        s.password = password;
        // B-04: store the desc's DPSESSION_* flags, not the
        // method's (reserved) flags argument.
        s.flags = sflags;
    });
    HResult::S_OK.0
}

pub unsafe extern "system" fn get_session_desc(
    _this: *mut c_void,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_session_desc_impl(_this, data, size) })
}

unsafe fn get_session_desc_impl(_this: *mut c_void, data: *mut c_void, size: *mut u32) -> u32 {
    let Some(have) = (unsafe { read_u32(size) }) else {
        return HResult::E_INVALIDARG.0;
    };
    let (inst, app, maxp, flags, cur, sname) = with_session(|s| {
        (
            s.session_guid,
            s.application_guid,
            s.max_players,
            s.flags,
            s.players.len() as u32,
            s.session_name.clone(),
        )
    });
    let blob = build_desc_blob(&inst, &app, flags, maxp, cur, &sname);
    let required = blob.len() as u32;
    if data.is_null() || (have as usize) < blob.len() {
        unsafe { write_u32(size, required) };
        return hresults::DPERR_BUFFERTOOSMALL.0;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(blob.as_ptr(), data as *mut u8, blob.len());
        // The name pointer field must reference the caller's buffer.
        put_u32(
            std::slice::from_raw_parts_mut(data as *mut u8, blob.len()),
            48,
            (data as usize + 80) as u32,
        );
        write_u32(size, required);
    }
    HResult::S_OK.0
}

pub unsafe extern "system" fn open(_this: *mut c_void, desc: *mut c_void, flags: u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { open_impl(_this, desc, flags) })
}

unsafe fn open_impl(_this: *mut c_void, desc: *mut c_void, flags: u32) -> u32 {
    if desc.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    const DPOPEN_JOIN: u32 = 0x0000_0001;
    const DPOPEN_CREATE: u32 = 0x0000_0002;
    let join_bit = flags & DPOPEN_JOIN != 0;
    let create_bit = flags & DPOPEN_CREATE != 0;
    // B-04: exactly one of JOIN/CREATE (JOIN|CREATE silently meant
    // CREATE before). DPOPEN_RETURNSTATUS (0x80) is accepted and
    // treated as a synchronous open (documented Dev simplification).
    if join_bit == create_bit {
        return HResult::E_INVALIDARG.0;
    }
    let Some((inst, app, maxp, dflags, pname, password)) =
        snapshot_desc(desc as *const DpSessionDesc2)
    else {
        return hresults::DPERR_INVALIDPARAMS.0;
    };
    let is_create = create_bit;
    let sflags = stored_session_flags(dflags, &password);
    let already = with_session(|s| {
        if s.state == SessionState::Hosting || s.state == SessionState::Joined {
            return true;
        }
        s.session_guid = inst;
        s.application_guid = app;
        s.max_players = maxp;
        // B-04: DPSESSION_* flags from the desc, not DPOPEN_*.
        s.flags = sflags;
        s.session_name = pname.clone();
        s.password = password.clone();
        if is_create {
            s.state = SessionState::Hosting;
        } else {
            s.state = SessionState::Joined;
            if s.players.is_empty() {
                let host_name = if pname.is_empty() {
                    "Host".to_string()
                } else {
                    pname
                };
                s.players.insert(
                    1,
                    PlayerInfo {
                        account: ansi_encode(&host_name),
                        name: host_name,
                        data: Vec::new(),
                        flags: 0,
                        local: false,
                        event: 0,
                    },
                );
            }
        }
        false
    });
    if already {
        return hresults::DPERR_ALREADYINITIALIZED.0;
    }
    if is_create {
        if super::transport::start_host() {
            HResult::S_OK.0
        } else {
            with_session(|s| s.reset(SessionState::Idle));
            super::transport::reset_transport_state();
            hresults::DPERR_CONNECTIONLOST.0
        }
    } else {
        super::transport::set_join_password(&ansi_encode(&password));
        match super::transport::join_host(&inst) {
            super::transport::JoinOutcome::Joined => HResult::S_OK.0,
            outcome => {
                // EV-040/B-16: roll back session AND transport
                // state (socket/host/password leaked before).
                with_session(|s| s.reset(SessionState::Idle));
                super::transport::reset_transport_state();
                match outcome {
                    super::transport::JoinOutcome::WrongPassword => {
                        hresults::DPERR_INVALIDPASSWORD.0
                    }
                    super::transport::JoinOutcome::NoNewPlayers => hresults::DPERR_NONEWPLAYERS.0,
                    super::transport::JoinOutcome::NoSessions => hresults::DPERR_NOSESSIONS.0,
                    _ => hresults::DPERR_CONNECTIONLOST.0,
                }
            }
        }
    }
}

type EnumConnectionsCb = unsafe extern "system" fn(
    *const Guid,
    *const c_void,
    u32,
    *const DpName,
    u32,
    *mut c_void,
) -> i32;

fn connection_blob(provider: &Guid) -> Vec<u8> {
    let mut blob = Vec::new();
    append_chunk(&mut blob, &guids::DPAID_TotalSize, &80u32.to_le_bytes());
    append_chunk(
        &mut blob,
        &guids::DPAID_ServiceProvider,
        &win32_abi::guid_bytes(provider),
    );
    blob.extend_from_slice(&[0u8; 20]);
    blob
}

pub unsafe extern "system" fn enum_connections(
    _this: *mut c_void,
    _app: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { enum_connections_impl(_this, _app, callback, ctx, _flags) })
}

unsafe fn enum_connections_impl(
    _this: *mut c_void,
    _app: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    _flags: u32,
) -> u32 {
    if callback.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let cb: EnumConnectionsCb = unsafe { std::mem::transmute_copy(&callback) };
    let providers: [(Guid, &str); 3] = [
        (guids::DPSPGUID_SERIAL, "Serial Connection For DirectPlay"),
        (guids::DPSPGUID_MODEM, "Modem Connection For DirectPlay"),
        (
            guids::DPSPGUID_TCPIP,
            "Internet TCP/IP Connection For DirectPlay",
        ),
    ];
    for (provider, display) in providers {
        let blob = connection_blob(&provider);
        debug_assert_eq!(blob.len(), 80);
        let cname = std::ffi::CString::new(display).unwrap();
        let dpname = DpName {
            dw_size: 16,
            dw_flags: 0,
            short_name: cname.as_ptr() as *mut u8,
            long_name: cname.as_ptr() as *mut u8,
        };
        let cont = unsafe {
            cb(
                &provider,
                blob.as_ptr() as *const c_void,
                blob.len() as u32,
                &dpname,
                0,
                ctx,
            )
        };
        if cont == 0 {
            break;
        }
    }
    HResult::S_OK.0
}

// -------------------------------------------------- Phase 10 slice 2: data

/// Hard cap for caller-supplied blob copies. FFI sizes are untrusted:
/// without a cap a bogus 4 GiB claim would attempt a 4 GiB allocation
/// and over-read the caller's buffer (bug hunt 2026-12-12, EV-030).
const MAX_COPY_SIZE: u32 = 16 * 1024 * 1024;

fn copy_in(ptr: *mut c_void, size: u32) -> Option<Vec<u8>> {
    if size == 0 {
        return Some(Vec::new());
    }
    if size > MAX_COPY_SIZE {
        return None;
    }
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(ptr as *const u8, size as usize) }.to_vec())
}

/// Shared size-probe/copy for blob getters (data payloads).
/// Caller has already validated `size` is non-null.
/// # Safety: `data` must be null or writable for up to `*size` bytes.
unsafe fn probe_or_copy(data: *mut c_void, size: *mut u32, payload: &[u8]) -> u32 {
    let have = unsafe { read_u32(size) }.unwrap_or(0);
    let required = payload.len() as u32;
    if (have as usize) < payload.len() || (data.is_null() && required > 0) {
        unsafe { write_u32(size, required) };
        return hresults::DPERR_BUFFERTOOSMALL.0;
    }
    if required > 0 {
        unsafe { std::ptr::copy_nonoverlapping(payload.as_ptr(), data as *mut u8, payload.len()) };
    }
    unsafe { write_u32(size, required) };
    HResult::S_OK.0
}

/// Shared DPNAME+inline-string writer for GetPlayerName/GetGroupName.
/// # Safety: same contract as `probe_or_copy`.
unsafe fn write_dpname(data: *mut c_void, size: *mut u32, pname: &str) -> u32 {
    // EV-054 (oracle differential): required size counts BOTH the
    // short and long name strings ("Tester" -> 30, "Alpha" -> 28
    // on Microsoft's runtime); both are written.
    // B-14/B-25: names are CP1252 bytes; pointer offsets derive
    // from the target pointer width (8/12 + data at 16 on the
    // 32-bit ABI; 8/16 + data at 24 on 64-bit hosts).
    let nameb = ansi_encode(pname);
    let ptr_w = core::mem::size_of::<usize>();
    let short_ptr_off = 8usize;
    let long_ptr_off = 8 + ptr_w;
    let data_off = long_ptr_off + ptr_w;
    let required = data_off + 2 * (nameb.len() + 1);
    let have = unsafe { read_u32(size) }.unwrap_or(0);
    if data.is_null() || (have as usize) < required {
        unsafe { write_u32(size, required as u32) };
        return hresults::DPERR_BUFFERTOOSMALL.0;
    }
    let base = data as *mut u8;
    unsafe {
        std::ptr::write_unaligned(base as *mut u32, data_off as u32);
        std::ptr::write_unaligned(base.add(4) as *mut u32, 0);
        std::ptr::write_unaligned(
            base.add(short_ptr_off) as *mut usize,
            base as usize + data_off,
        );
        std::ptr::write_unaligned(
            base.add(long_ptr_off) as *mut usize,
            base as usize + data_off + nameb.len() + 1,
        );
        std::ptr::copy_nonoverlapping(nameb.as_ptr(), base.add(data_off), nameb.len());
        *base.add(data_off + nameb.len()) = 0;
        let long_off = data_off + nameb.len() + 1;
        std::ptr::copy_nonoverlapping(nameb.as_ptr(), base.add(long_off), nameb.len());
        *base.add(long_off + nameb.len()) = 0;
        write_u32(size, required as u32);
    }
    HResult::S_OK.0
}

pub unsafe extern "system" fn set_player_data(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: u32,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { set_player_data_impl(_this, id, data, size, _flags) })
}

unsafe fn set_player_data_impl(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: u32,
    _flags: u32,
) -> u32 {
    let Some(bytes) = copy_in(data, size) else {
        return HResult::E_INVALIDARG.0;
    };
    let wire = bytes.clone();
    let transport_active = super::transport::transport_active();
    let result = with_session(|s| match s.players.get_mut(&id) {
        Some(_) if transport_active && bytes.len() > super::transport::MAX_ENTITY_DATA => {
            Err(hresults::DPERR_SENDTOOBIG.0)
        }
        Some(p) => {
            p.data = bytes;
            Ok(())
        }
        None => Err(hresults::DPERR_INVALIDPLAYER.0),
    });
    match result {
        Ok(()) => {
            // B-05: replicate local player-data changes (host applies
            // + relays; joined endpoints send to the host).
            super::transport::replicate(super::transport::encode_player_data(id, &wire));
            HResult::S_OK.0
        }
        Err(hr) => hr,
    }
}

pub unsafe extern "system" fn get_player_data(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_player_data_impl(_this, id, data, size, _flags) })
}

unsafe fn get_player_data_impl(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let found = with_session(|s| s.players.get(&id).map(|p| p.data.clone()));
    match found {
        Some(bytes) => unsafe { probe_or_copy(data, size, &bytes) },
        None => hresults::DPERR_INVALIDPLAYER.0,
    }
}

pub unsafe extern "system" fn set_player_name(
    _this: *mut c_void,
    id: u32,
    name: *mut DpName,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { set_player_name_impl(_this, id, name, _flags) })
}

unsafe fn set_player_name_impl(_this: *mut c_void, id: u32, name: *mut DpName, _flags: u32) -> u32 {
    let pname = unsafe { name_from_dpname(name) };
    let wire = pname.clone();
    let ok = with_session(|s| match s.players.get_mut(&id) {
        Some(p) => {
            p.name = pname;
            true
        }
        None => false,
    });
    if ok {
        // B-05: renames replicate (CreatePlayer already announced;
        // SetPlayerName previously never left this endpoint).
        super::transport::announce_name(id, &wire);
        HResult::S_OK.0
    } else {
        hresults::DPERR_INVALIDPLAYER.0
    }
}

// ------------------------------------------------- Phase 10 slice 2: groups

fn create_group_impl(parent: u32, gname: String, bytes: Vec<u8>, owner: u32, flags: u32) -> u32 {
    with_session(|s| {
        let id = s.alloc_id();
        // B-22: never store a group under the exhaustion sentinel
        // 0 (callers check the return; the entry previously stayed).
        if id == 0 {
            return 0;
        }
        s.groups.insert(
            id,
            GroupInfo {
                name: gname,
                data: bytes,
                parent,
                members: std::collections::BTreeSet::new(),
                owner,
                flags,
                connection: connection_blob(&guids::DPSPGUID_TCPIP),
            },
        );
        id
    })
}

/// Lowest local player id (group owner default, B-22) or 1.
fn default_group_owner() -> u32 {
    with_session(|s| {
        s.players
            .iter()
            .find(|(_, p)| p.local)
            .map(|(id, _)| *id)
            .unwrap_or(1)
    })
}

/// B-05: fan a freshly created group out to peers (host) or the
/// host (joined client).
fn replicate_group_add(id: u32) {
    let snap = with_session(|s| {
        s.groups.get(&id).map(|g| {
            (
                g.parent,
                g.owner,
                g.flags,
                ansi_encode(&g.name),
                g.data.clone(),
            )
        })
    });
    if let Some((parent, owner, flags, name, data)) = snap {
        super::transport::replicate(super::transport::encode_group_add(
            id, parent, owner, flags, &name, &data,
        ));
    }
}

pub unsafe extern "system" fn create_group(
    _this: *mut c_void,
    out_id: *mut u32,
    name: *mut DpName,
    data: *mut c_void,
    data_size: u32,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { create_group_entry_impl(_this, out_id, name, data, data_size, _flags) })
}

unsafe fn create_group_entry_impl(
    _this: *mut c_void,
    out_id: *mut u32,
    name: *mut DpName,
    data: *mut c_void,
    data_size: u32,
    _flags: u32,
) -> u32 {
    if out_id.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    // EV-036: same seeding class as EV-033 Send — see create_player.
    if !with_session(|s| s.state == SessionState::Hosting || s.state == SessionState::Joined) {
        return hresults::DPERR_UNINITIALIZED.0;
    }
    let Some(bytes) = copy_in(data, data_size) else {
        return HResult::E_INVALIDARG.0;
    };
    let gname = unsafe { name_from_dpname(name) };
    let wire_name = ansi_encode(&gname);
    if super::transport::transport_active()
        && !super::transport::group_add_fits_packet(wire_name.len(), bytes.len())
    {
        return hresults::DPERR_SENDTOOBIG.0;
    }
    let id = create_group_impl(0, gname, bytes, default_group_owner(), _flags);
    if id == 0 {
        return hresults::DPERR_CANTCREATEGROUP.0;
    }
    replicate_group_add(id);
    unsafe { write_u32(out_id, id) };
    HResult::S_OK.0
}

pub unsafe extern "system" fn create_group_in_group(
    _this: *mut c_void,
    parent: u32,
    out_id: *mut u32,
    name: *mut DpName,
    data: *mut c_void,
    data_size: u32,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe {
        create_group_in_group_impl(_this, parent, out_id, name, data, data_size, _flags)
    })
}

unsafe fn create_group_in_group_impl(
    _this: *mut c_void,
    parent: u32,
    out_id: *mut u32,
    name: *mut DpName,
    data: *mut c_void,
    data_size: u32,
    _flags: u32,
) -> u32 {
    if out_id.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    // EV-036: same seeding class as EV-033 Send — see create_player.
    if !with_session(|s| s.state == SessionState::Hosting || s.state == SessionState::Joined) {
        return hresults::DPERR_UNINITIALIZED.0;
    }
    let parent_ok = with_session(|s| s.groups.contains_key(&parent));
    if !parent_ok {
        return hresults::DPERR_INVALIDGROUP.0;
    }
    let Some(bytes) = copy_in(data, data_size) else {
        return HResult::E_INVALIDARG.0;
    };
    let gname = unsafe { name_from_dpname(name) };
    let wire_name = ansi_encode(&gname);
    if super::transport::transport_active()
        && !super::transport::group_add_fits_packet(wire_name.len(), bytes.len())
    {
        return hresults::DPERR_SENDTOOBIG.0;
    }
    let id = create_group_impl(parent, gname, bytes, default_group_owner(), _flags);
    if id == 0 {
        return hresults::DPERR_CANTCREATEGROUP.0;
    }
    replicate_group_add(id);
    unsafe { write_u32(out_id, id) };
    HResult::S_OK.0
}

pub unsafe extern "system" fn destroy_group(_this: *mut c_void, id: u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { destroy_group_impl(_this, id) })
}

unsafe fn destroy_group_impl(_this: *mut c_void, id: u32) -> u32 {
    // Children are reparented to the destroyed group's parent instead
    // of being orphaned with a dangling parent id (hunt 2026-12-12,
    // EV-033; previously documented as "no cascade" — the orphaned
    // parent pointer was the defect). Members of the destroyed group
    // itself are dropped with it; child groups survive.
    let removed = with_session(|s| {
        let Some(dead) = s.groups.remove(&id) else {
            return false;
        };
        let new_parent = dead.parent;
        for g in s.groups.values_mut() {
            if g.parent == id {
                g.parent = new_parent;
            }
        }
        true
    });
    if removed {
        super::transport::replicate(super::transport::encode_group_del(id));
        HResult::S_OK.0
    } else {
        hresults::DPERR_INVALIDGROUP.0
    }
}

pub unsafe extern "system" fn add_player_to_group(
    _this: *mut c_void,
    group: u32,
    player: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { add_player_to_group_impl(_this, group, player) })
}

unsafe fn add_player_to_group_impl(_this: *mut c_void, group: u32, player: u32) -> u32 {
    let hr = with_session(|s| {
        if !s.groups.contains_key(&group) {
            return hresults::DPERR_INVALIDGROUP.0;
        }
        if !s.players.contains_key(&player) {
            return hresults::DPERR_INVALIDPLAYER.0;
        }
        let Some(g) = s.groups.get_mut(&group) else {
            return hresults::DPERR_INVALIDGROUP.0;
        };
        g.members.insert(player);
        HResult::S_OK.0
    });
    if hr == HResult::S_OK.0 {
        super::transport::replicate(super::transport::encode_group_member(group, player, true));
    }
    hr
}

pub unsafe extern "system" fn delete_player_from_group(
    _this: *mut c_void,
    group: u32,
    player: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { delete_player_from_group_impl(_this, group, player) })
}

unsafe fn delete_player_from_group_impl(_this: *mut c_void, group: u32, player: u32) -> u32 {
    let hr = with_session(|s| {
        if !s.groups.contains_key(&group) {
            return hresults::DPERR_INVALIDGROUP.0;
        }
        if !s.players.contains_key(&player) {
            return hresults::DPERR_INVALIDPLAYER.0;
        }
        let Some(g) = s.groups.get_mut(&group) else {
            return hresults::DPERR_INVALIDGROUP.0;
        };
        g.members.remove(&player);
        HResult::S_OK.0
    });
    if hr == HResult::S_OK.0 {
        super::transport::replicate(super::transport::encode_group_member(group, player, false));
    }
    hr
}

fn invoke_name_callbacks(
    callback: *mut c_void,
    ctx: *mut c_void,
    snapshot: Vec<(u32, String, u32, u32)>,
) -> u32 {
    if callback.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let cb: EnumPlayersCb = unsafe { std::mem::transmute_copy(&callback) };
    for (id, gname, ptype, pflags) in snapshot {
        let cname = std::ffi::CString::new(ansi_encode(&gname))
            .unwrap_or_else(|_| std::ffi::CString::new("").unwrap());
        let dpname = DpName {
            dw_size: 16,
            dw_flags: 0,
            short_name: cname.as_ptr() as *mut u8,
            long_name: cname.as_ptr() as *mut u8,
        };
        let cont = unsafe { cb(id, ptype, &dpname, pflags, ctx) };
        if cont == 0 {
            break;
        }
    }
    HResult::S_OK.0
}

/// B-09 group snapshot row: (id, name, DPPLAYERTYPE_GROUP, flags)
/// with DPGROUP_LOCAL set when the group has a local member.
/// LOCAL/REMOTE enumeration filter shared by EnumPlayers/EnumGroups:
/// both bits set or neither = all rows.
fn local_remote_match(flags: u32, is_local: bool) -> bool {
    let want_local = flags & DPENUMPLAYERS_LOCAL != 0;
    let want_remote = flags & DPENUMPLAYERS_REMOTE != 0;
    want_local == want_remote || (want_local && is_local) || (want_remote && !is_local)
}

fn group_snapshot_row(s: &SessionInner, id: u32, g: &GroupInfo) -> (u32, String, u32, u32) {
    let has_local = g
        .members
        .iter()
        .any(|m| s.players.get(m).is_some_and(|p| p.local))
        || s.assigned_player_id.is_some_and(|a| g.members.contains(&a));
    (
        id,
        g.name.clone(),
        DPPLAYERTYPE_GROUP,
        g.flags | if has_local { DPPLAYER_LOCAL } else { 0 },
    )
}

/// B-09 player snapshot row for group-member enumeration.
fn player_snapshot_row(id: u32, p: &PlayerInfo) -> (u32, String, u32, u32) {
    (
        id,
        p.name.clone(),
        DPPLAYERTYPE_PLAYER,
        p.flags | if p.local { DPPLAYER_LOCAL } else { 0 },
    )
}

pub unsafe extern "system" fn enum_groups(
    _this: *mut c_void,
    _guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { enum_groups_impl(_this, _guid, callback, ctx, _flags) })
}

unsafe fn enum_groups_impl(
    _this: *mut c_void,
    _guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    let snapshot: Vec<(u32, String, u32, u32)> = with_session(|s| {
        s.groups
            .iter()
            .map(|(id, g)| group_snapshot_row(s, *id, g))
            .filter(|(_, _, _, f)| local_remote_match(flags, f & DPPLAYER_LOCAL != 0))
            .collect()
    });
    invoke_name_callbacks(callback, ctx, snapshot)
}

pub unsafe extern "system" fn enum_group_players(
    _this: *mut c_void,
    group: u32,
    _guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { enum_group_players_impl(_this, group, _guid, callback, ctx, _flags) })
}

unsafe fn enum_group_players_impl(
    _this: *mut c_void,
    group: u32,
    _guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    let snapshot = with_session(|s| {
        let g = s.groups.get(&group)?;
        Some(
            g.members
                .iter()
                .filter_map(|pid| s.players.get(pid).map(|p| player_snapshot_row(*pid, p)))
                .filter(|(_, _, _, f)| local_remote_match(flags, f & DPPLAYER_LOCAL != 0))
                .collect::<Vec<_>>(),
        )
    });
    match snapshot {
        Some(list) => invoke_name_callbacks(callback, ctx, list),
        None => hresults::DPERR_INVALIDGROUP.0,
    }
}

pub unsafe extern "system" fn get_group_name(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_group_name_impl(_this, id, data, size) })
}

unsafe fn get_group_name_impl(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let found = with_session(|s| s.groups.get(&id).map(|g| g.name.clone()));
    match found {
        Some(gname) => unsafe { write_dpname(data, size, &gname) },
        None => hresults::DPERR_INVALIDGROUP.0,
    }
}

pub unsafe extern "system" fn set_group_name(
    _this: *mut c_void,
    id: u32,
    name: *mut DpName,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { set_group_name_impl(_this, id, name, _flags) })
}

unsafe fn set_group_name_impl(_this: *mut c_void, id: u32, name: *mut DpName, _flags: u32) -> u32 {
    let gname = unsafe { name_from_dpname(name) };
    let wire = ansi_encode(&gname);
    let ok = with_session(|s| match s.groups.get_mut(&id) {
        Some(g) => {
            g.name = gname;
            true
        }
        None => false,
    });
    if ok {
        super::transport::replicate(super::transport::encode_group_name(id, &wire));
        HResult::S_OK.0
    } else {
        hresults::DPERR_INVALIDGROUP.0
    }
}

pub unsafe extern "system" fn set_group_data(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: u32,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { set_group_data_impl(_this, id, data, size, _flags) })
}

unsafe fn set_group_data_impl(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: u32,
    _flags: u32,
) -> u32 {
    let Some(bytes) = copy_in(data, size) else {
        return HResult::E_INVALIDARG.0;
    };
    let wire = bytes.clone();
    let transport_active = super::transport::transport_active();
    let result = with_session(|s| match s.groups.get_mut(&id) {
        Some(_) if transport_active && bytes.len() > super::transport::MAX_ENTITY_DATA => {
            Err(hresults::DPERR_SENDTOOBIG.0)
        }
        Some(g) => {
            g.data = bytes;
            Ok(())
        }
        None => Err(hresults::DPERR_INVALIDGROUP.0),
    });
    match result {
        Ok(()) => {
            super::transport::replicate(super::transport::encode_group_data(id, &wire));
            HResult::S_OK.0
        }
        Err(hr) => hr,
    }
}

pub unsafe extern "system" fn get_group_data(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_group_data_impl(_this, id, data, size, _flags) })
}

unsafe fn get_group_data_impl(
    _this: *mut c_void,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let found = with_session(|s| s.groups.get(&id).map(|g| g.data.clone()));
    match found {
        Some(bytes) => unsafe { probe_or_copy(data, size, &bytes) },
        None => hresults::DPERR_INVALIDGROUP.0,
    }
}

// ---------------------------------------------- Phase 10 slice 2: messaging

fn send_impl(from: u32, to: u32, flags: u32, data: *mut c_void, size: u32) -> u32 {
    send_impl_id(from, to, flags, data, size, 0).0
}

fn send_impl_id(
    from: u32,
    to: u32,
    flags: u32,
    data: *mut c_void,
    size: u32,
    priority: u32,
) -> (u32, u32) {
    let Some(bytes) = copy_in(data, size) else {
        return (HResult::E_INVALIDARG.0, 0);
    };
    let route_bytes = bytes.clone();
    // EV-046: checked before the session lock (transport lock must
    // never be taken while holding it — host_loop takes transport
    // then session in scoped blocks).
    let transport_active = super::transport::transport_active();
    // B-02/B-18: validate sender/recipient, queue locally only when
    // a local player is the recipient, and expand group recipients
    // to member routes. The message ID is assigned for every
    // accepted send (SendEx completion tracking), queued or not.
    let queued = with_session(|s| -> Result<(u32, Vec<u32>, Vec<u32>, bool), u32> {
        // Hunt 2026-12-12 (EV-033): require an active session.
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return Err(hresults::DPERR_UNINITIALIZED.0);
        }
        // EV-046: over the DPX1 datagram cap with transport active.
        if transport_active && bytes.len() > super::transport::MAX_REMOTE_DATA {
            return Err(hresults::DPERR_SENDTOOBIG.0);
        }
        // B-18: sender must be a local player; recipient must be
        // ALLPLAYERS, a known player, or a known group.
        if !s.players.get(&from).is_some_and(|p| p.local) {
            return Err(hresults::DPERR_INVALIDPLAYER.0);
        }
        if to != 0 && !s.players.contains_key(&to) && !s.groups.contains_key(&to) {
            return Err(hresults::DPERR_INVALIDPLAYER.0);
        }
        let id = s.next_msg_id;
        s.next_msg_id = s.next_msg_id.wrapping_add(1);
        if s.next_msg_id == 0 {
            s.next_msg_id = 1;
        }
        let mut signal_ids = Vec::new();
        if is_local_recipient(s, from, to) {
            // EV-055: bound queue growth (see MAX_QUEUE_*).
            if s.queue.len() >= MAX_QUEUE_MSGS || s.queued_bytes + bytes.len() > MAX_QUEUE_BYTES {
                return Err(hresults::DPERR_QUEUEFULL.0);
            }
            signal_ids = local_recipients(s, from, to);
            let n = bytes.len();
            s.queue.push_back(Msg {
                id,
                from,
                to,
                flags,
                priority,
                data: bytes,
            });
            s.queued_bytes += n;
        }
        let (group_members, is_group) = match s.groups.get(&to) {
            Some(g) => (g.members.iter().copied().collect(), true),
            None => (Vec::new(), false),
        };
        Ok((id, signal_ids, group_members, is_group))
    });
    let (id, signal_ids, group_members, is_group) = match queued {
        Ok(v) => v,
        Err(code) => return (code, 0),
    };
    signal_player_events(&signal_ids);
    if is_group {
        for member in &group_members {
            super::transport::route_outbound(from, *member, flags, &route_bytes);
        }
    } else {
        super::transport::route_outbound(from, to, flags, &route_bytes);
    }
    (HResult::S_OK.0, id)
}

pub unsafe extern "system" fn send(
    _this: *mut c_void,
    from: u32,
    to: u32,
    flags: u32,
    data: *mut c_void,
    size: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { send_entry_impl(_this, from, to, flags, data, size) })
}

unsafe fn send_entry_impl(
    _this: *mut c_void,
    from: u32,
    to: u32,
    flags: u32,
    data: *mut c_void,
    size: u32,
) -> u32 {
    send_impl(from, to, flags, data, size)
}

pub unsafe extern "system" fn send_ex(
    _this: *mut c_void,
    from: u32,
    to: u32,
    flags: u32,
    data: *mut c_void,
    size: u32,
    _priority: u32,
    _recipient_flags: u32,
    _reserved_ptr: *mut c_void,
    _reserved_size: *mut u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe {
        send_ex_impl(
            _this,
            from,
            to,
            flags,
            data,
            size,
            _priority,
            _recipient_flags,
            _reserved_ptr,
            _reserved_size,
        )
    })
}

#[allow(clippy::too_many_arguments)] // slot 49 SendEx signature is fixed by the vtable
unsafe fn send_ex_impl(
    _this: *mut c_void,
    from: u32,
    to: u32,
    flags: u32,
    data: *mut c_void,
    size: u32,
    _priority: u32,
    _recipient_flags: u32,
    _reserved_ptr: *mut c_void,
    _reserved_size: *mut u32,
) -> u32 {
    // B-08: priority is recorded on the queued message (SendEx
    // priority semantics); CancelPriority ranges over it.
    let (hr, id) = send_impl_id(from, to, flags, data, size, _priority);
    if hr == HResult::S_OK.0 {
        unsafe { write_u32(_reserved_size, id) };
    }
    hr
}

pub unsafe extern "system" fn get_message_count(
    _this: *mut c_void,
    id: u32,
    out_count: *mut u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_message_count_impl(_this, id, out_count) })
}

unsafe fn get_message_count_impl(_this: *mut c_void, id: u32, out_count: *mut u32) -> u32 {
    if out_count.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    super::transport::poll_inbound();
    // B-02: count only messages actually addressed to `id`
    // (direct, broadcast, or via a group containing `id`).
    let count = with_session(|s| {
        if s.players.contains_key(&id) {
            Some(
                s.queue
                    .iter()
                    .filter(|m| {
                        m.to == id
                            || m.to == 0
                            || s.groups.get(&m.to).is_some_and(|g| g.members.contains(&id))
                    })
                    .count() as u32,
            )
        } else {
            None
        }
    });
    match count {
        Some(n) => {
            unsafe { write_u32(out_count, n) };
            HResult::S_OK.0
        }
        None => hresults::DPERR_INVALIDPLAYER.0,
    }
}

pub unsafe extern "system" fn receive(
    _this: *mut c_void,
    out_from: *mut u32,
    out_to: *mut u32,
    flags: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { receive_impl(_this, out_from, out_to, flags, data, size) })
}

/// Rewrite DPMSG_*/DPCHAT pointer fields in a freshly copied
/// system/chat message to point into the caller's receive buffer
/// (B-05/B-21). Only for from==DPID_SYSMSG messages; 32-bit ABI
/// pointer fields (the shipped DLL target). On 64-bit hosts the
/// layout stays as built (offsets still valid, pointers stale) —
/// host tests assert trailing bytes, not pointer values.
fn fixup_message_pointers(base: *mut u8, len: usize) {
    #[cfg(target_pointer_width = "32")]
    {
        if len < 4 || base.is_null() {
            return;
        }
        let buf = unsafe { std::slice::from_raw_parts_mut(base, len) };
        let dwtype = get_u32(buf, 0);
        let b = base as usize;
        let put = |buf: &mut [u8], off: usize, v: u32| {
            if off + 4 <= buf.len() {
                put_u32(buf, off, v);
            }
        };
        let strlen_at = |buf: &[u8], off: usize| -> usize {
            buf[off..].iter().position(|&c| c == 0).unwrap_or(0)
        };
        match dwtype {
            x if x == DPSYS_CREATEPLAYERORGROUP && len >= 48 => {
                let dlen = get_u32(buf, 20) as usize;
                let short_off = 48 + dlen;
                put(buf, 16, (b + 48) as u32); // lpData
                if short_off < len {
                    put(buf, 32, (b + short_off) as u32); // dpnName.lpszShortName
                    let long_off = short_off + strlen_at(buf, short_off) + 1;
                    if long_off < len {
                        put(buf, 36, (b + long_off) as u32);
                    }
                }
            }
            x if x == DPSYS_DESTROYPLAYERORGROUP && len >= 52 => {
                let llen = get_u32(buf, 16) as usize;
                let rlen = get_u32(buf, 24) as usize;
                let remote_off = 52 + llen;
                put(buf, 12, (b + 52) as u32); // lpLocalData
                put(buf, 20, (b + remote_off) as u32); // lpRemoteData
                let name_off = remote_off + rlen;
                if name_off < len {
                    put(buf, 36, (b + name_off) as u32);
                    let long_off = name_off + strlen_at(buf, name_off) + 1;
                    if long_off < len {
                        put(buf, 40, (b + long_off) as u32);
                    }
                }
            }
            x if x == DPSYS_SETPLAYERORGROUPDATA && len >= 20 => {
                put(buf, 12, (b + 20) as u32); // lpData
            }
            x if x == DPSYS_SETPLAYERORGROUPNAME && len >= 28 => {
                put(buf, 20, (b + 28) as u32); // dpnName short
                let long_off = 28 + strlen_at(buf, 28) + 1;
                if long_off < len {
                    put(buf, 24, (b + long_off) as u32);
                }
            }
            x if x == DPSYS_CHAT && len >= 36 => {
                put(buf, 20, (b + 24) as u32); // lpChat
                put(buf, 32, (b + 36) as u32); // DPCHAT.lpszMessage
            }
            _ => {}
        }
    }
    #[cfg(not(target_pointer_width = "32"))]
    {
        let _ = (base, len);
    }
}

unsafe fn receive_impl(
    _this: *mut c_void,
    out_from: *mut u32,
    out_to: *mut u32,
    flags: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    super::transport::poll_inbound();
    // DPRECEIVE_FROMPLAYER (0x04): *out_from on input selects the
    // sender. DPRECEIVE_TOPLAYER (0x02): *out_to on input selects
    // the recipient player (broadcast/group messages for that
    // player also match). DPRECEIVE_PEEK (0x08): no pop.
    // (Reference bug 2.7: flags were ignored; B-02: TOPLAYER too.)
    let filter_from = flags & DPRECEIVE_FROMPLAYER != 0;
    let desired_from = if filter_from {
        unsafe { read_u32(out_from) }.unwrap_or(0)
    } else {
        0
    };
    let desired_to = if flags & DPRECEIVE_TOPLAYER != 0 {
        unsafe { read_u32(out_to) }.unwrap_or(0)
    } else {
        0
    };
    let have = unsafe { read_u32(size) }.unwrap_or(0);
    // Single critical section (BUG_REPORT B3): probe or take ownership
    // atomically, so the delivered payload always matches the removed
    // message. PEEK clones inside the same section without removing.
    enum Step {
        Empty,
        TooSmall { from: u32, to: u32, required: u32 },
        Ready { from: u32, to: u32, bytes: Vec<u8> },
    }
    let step = with_session(|s| {
        let Some(pos) = s.queue.iter().position(|m| {
            (!filter_from || m.from == desired_from)
                && (flags & DPRECEIVE_TOPLAYER == 0
                    || desired_to == 0
                    || m.to == desired_to
                    || m.to == 0
                    || s.groups
                        .get(&m.to)
                        .is_some_and(|g| g.members.contains(&desired_to)))
        }) else {
            return Step::Empty;
        };
        let required = s.queue[pos].data.len() as u32;
        if data.is_null() || have < required {
            return Step::TooSmall {
                from: s.queue[pos].from,
                to: s.queue[pos].to,
                required,
            };
        }
        if flags & 0x08 != 0 {
            let m = &s.queue[pos];
            Step::Ready {
                from: m.from,
                to: m.to,
                bytes: m.data.clone(),
            }
        } else {
            let Some(m) = s.queue.remove(pos) else {
                return Step::Empty;
            };
            s.queued_bytes = s.queued_bytes.saturating_sub(m.data.len());
            Step::Ready {
                from: m.from,
                to: m.to,
                bytes: m.data,
            }
        }
    });
    match step {
        Step::Empty => hresults::DPERR_NOMESSAGES.0,
        Step::TooSmall { from, to, required } => {
            unsafe {
                write_u32(out_from, from);
                write_u32(out_to, to);
                write_u32(size, required);
            }
            hresults::DPERR_BUFFERTOOSMALL.0
        }
        Step::Ready { from, to, bytes } => {
            if !bytes.is_empty() {
                unsafe {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), data as *mut u8, bytes.len());
                }
                // B-05/B-21: system/chat pointers must reference the
                // caller's buffer, not our queued allocation.
                if from == DPID_SYSMSG {
                    fixup_message_pointers(data as *mut u8, bytes.len());
                }
            }
            unsafe {
                write_u32(out_from, from);
                write_u32(out_to, to);
                write_u32(size, bytes.len() as u32);
            }
            HResult::S_OK.0
        }
    }
}

// -------------------------------------------- Phase 10 slice 2: EnumSessions

type EnumSessionsCb =
    unsafe extern "system" fn(*const DpSessionDesc2, *mut u32, u32, *mut c_void) -> i32;

pub unsafe extern "system" fn enum_sessions(
    _this: *mut c_void,
    template: *mut c_void,
    timeout: u32,
    callback: *mut c_void,
    ctx: *mut c_void,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { enum_sessions_impl(_this, template, timeout, callback, ctx, _flags) })
}

unsafe fn enum_sessions_impl(
    _this: *mut c_void,
    template: *mut c_void,
    timeout: u32,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    if callback.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    // B-23: a template smaller than DPSESSIONDESC2 is invalid
    // (validated before any field beyond dwSize is read).
    let (t_inst, t_app) = if template.is_null() {
        (Guid::ZERO, Guid::ZERO)
    } else {
        let dw_size = unsafe { std::ptr::read_unaligned(template as *const u32) };
        if dw_size < 80 {
            return hresults::DPERR_INVALIDPARAMS.0;
        }
        let t = unsafe { &*(template as *const DpSessionDesc2) };
        (t.guid_instance, t.guid_application)
    };
    let cb: EnumSessionsCb = unsafe { std::mem::transmute_copy(&callback) };
    let send_timedout = |cb: EnumSessionsCb, timeout: u32, ctx: *mut c_void| unsafe {
        let mut tv = timeout;
        cb(std::ptr::null(), &mut tv, DPESC_TIMEDOUT, ctx)
    };
    // B-11: STOPASYNC ends an async enumeration immediately.
    if flags & DPENUMSESSIONS_STOPASYNC != 0 {
        send_timedout(cb, timeout, ctx);
        return HResult::S_OK.0;
    }
    let local_active =
        with_session(|s| s.state == SessionState::Hosting || s.state == SessionState::Joined);
    if !local_active {
        // Remote discovery (Phase 11): broadcast DISCOVER, invoke
        // the callback per ANNOUNCE responder.
        // B-11 async approximation: ASYNC polls re-discover with a
        // short budget instead of blocking for the full timeout
        // (timeout==0 sync means "do not wait").
        let app_filter = if t_app == Guid::ZERO {
            None
        } else {
            Some(t_app)
        };
        let budget = if flags & DPENUMSESSIONS_ASYNC != 0 {
            if timeout == 0 { 30 } else { timeout.min(200) }
        } else {
            timeout
        };
        let results = super::transport::discover(budget, app_filter);
        let mut stopped = false;
        for (_addr, mut blob) in results {
            sanitize_announce_blob(&mut blob);
            if blob.len() < 80 {
                continue;
            }
            let sflags = get_u32(&blob, 4);
            let maxp = get_u32(&blob, 40);
            let cur = get_u32(&blob, 44);
            if !session_available(sflags, maxp, cur, flags) {
                continue;
            }
            let inst = guid_from_bytes(&blob[8..24]);
            if t_inst != Guid::ZERO && t_inst != inst {
                continue;
            }
            // Name bytes (through the first NUL) in their own
            // allocation; the desc struct itself is stack-aligned
            // (B-19/B-25: never cast an untrusted Vec<u8> buffer).
            let mut name_buf: Vec<u8> = blob[80..].to_vec();
            if let Some(pos) = name_buf.iter().position(|&b| b == 0) {
                name_buf.truncate(pos + 1);
            } else {
                name_buf.push(0);
            }
            let desc = DpSessionDesc2 {
                dw_size: 80,
                dw_flags: sflags,
                guid_instance: inst,
                guid_application: guid_from_bytes(&blob[24..40]),
                dw_max_players: maxp,
                dw_current_players: cur,
                session_name: name_buf.as_mut_ptr(),
                password: std::ptr::null_mut(),
                dw_reserved1: 0,
                dw_reserved2: 0,
                dw_user1: 0,
                dw_user2: 0,
                dw_user3: 0,
                dw_user4: 0,
            };
            let mut tv = timeout;
            let cont = unsafe { cb(&desc, &mut tv, 0, ctx) };
            if cont == 0 {
                stopped = true;
                break;
            }
        }
        if !stopped {
            send_timedout(cb, timeout, ctx);
        }
        return HResult::S_OK.0;
    }
    let snapshot = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return None;
        }
        if t_inst != Guid::ZERO && t_inst != s.session_guid {
            return None;
        }
        if t_app != Guid::ZERO && t_app != s.application_guid {
            return None;
        }
        Some((
            s.session_guid,
            s.application_guid,
            s.flags,
            s.max_players,
            s.players.len() as u32,
            s.session_name.clone(),
        ))
    });
    let Some((inst, app, sflags, maxp, cur, sname)) = snapshot else {
        send_timedout(cb, timeout, ctx);
        return HResult::S_OK.0;
    };
    if !session_available(sflags, maxp, cur, flags) {
        send_timedout(cb, timeout, ctx);
        return HResult::S_OK.0;
    }
    let mut name_buf = ansi_encode(&sname);
    name_buf.push(0);
    let desc = DpSessionDesc2 {
        dw_size: 80,
        dw_flags: sflags,
        guid_instance: inst,
        guid_application: app,
        dw_max_players: maxp,
        dw_current_players: cur,
        session_name: name_buf.as_mut_ptr(),
        password: std::ptr::null_mut(),
        dw_reserved1: 0,
        dw_reserved2: 0,
        dw_user1: 0,
        dw_user2: 0,
        dw_user3: 0,
        dw_user4: 0,
    };
    let mut timeout_val = timeout;
    let cont = unsafe { cb(&desc, &mut timeout_val, 0, ctx) };
    if cont != 0 {
        send_timedout(cb, timeout, ctx);
    }
    HResult::S_OK.0
}

/// B-11 availability filter for EnumSessions results.
fn session_available(sflags: u32, maxp: u32, cur: u32, enum_flags: u32) -> bool {
    if enum_flags & DPENUMSESSIONS_ALL != 0 {
        return true;
    }
    if sflags & (DPSESSION_NEWPLAYERSDISABLED | DPSESSION_JOINDISABLED) != 0 {
        return false;
    }
    if maxp != 0 && cur >= maxp {
        return false;
    }
    if sflags & DPSESSION_PASSWORDREQUIRED != 0 && enum_flags & DPENUMSESSIONS_PASSWORDREQUIRED == 0
    {
        return false;
    }
    true
}

/// B-19: never hand the callback a raw remote desc: fix dwSize,
/// drop the password/reserved pointer fields, and clamp counts.
fn sanitize_announce_blob(blob: &mut Vec<u8>) {
    if blob.len() >= 80 {
        put_u32(blob, 0, 80);
        blob[52..56].fill(0); // lpszPassword: no remote pointers
        blob[56..64].fill(0); // dwReserved1/2
        let maxp = get_u32(blob, 40).min(0x0001_0000);
        put_u32(blob, 40, maxp);
        let cur = get_u32(blob, 44);
        let cur = if maxp != 0 {
            cur.min(maxp)
        } else {
            cur.min(0x0001_0000)
        };
        put_u32(blob, 44, cur);
    }
}

fn guid_from_bytes(b: &[u8]) -> Guid {
    let mut d4 = [0u8; 8];
    d4.copy_from_slice(&b[8..16]);
    Guid::new(
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
        d4,
    )
}

// ------------------------------------------ Phase 10 slice 3: completion

pub unsafe extern "system" fn add_group_to_group(
    _this: *mut c_void,
    parent: u32,
    group: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { add_group_to_group_impl(_this, parent, group) })
}

unsafe fn add_group_to_group_impl(_this: *mut c_void, parent: u32, group: u32) -> u32 {
    let hr = with_session(|s| {
        if !s.groups.contains_key(&parent) || !s.groups.contains_key(&group) {
            return hresults::DPERR_INVALIDGROUP.0;
        }
        // Hunt 2026-12-12 (EV-033): reject self-parenting and cycles —
        // walking up from `parent` must not reach `group`. The walk is
        // bounded by the group count so a pre-existing cycle (from
        // state inserted before this guard) cannot spin forever.
        let mut cur = parent;
        for _ in 0..=s.groups.len() {
            if cur == 0 {
                break;
            }
            if cur == group {
                return hresults::DPERR_INVALIDGROUP.0;
            }
            match s.groups.get(&cur) {
                Some(g) => cur = g.parent,
                None => break,
            }
        }
        if cur != 0 && s.groups.contains_key(&cur) {
            // Walk exhausted without reaching 0: parent chain cycles.
            return hresults::DPERR_INVALIDGROUP.0;
        }
        let Some(g) = s.groups.get_mut(&group) else {
            return hresults::DPERR_INVALIDGROUP.0;
        };
        g.parent = parent;
        HResult::S_OK.0
    });
    if hr == HResult::S_OK.0 {
        super::transport::replicate(super::transport::encode_group_parent(parent, group, true));
    }
    hr
}

pub unsafe extern "system" fn delete_group_from_group(
    _this: *mut c_void,
    parent: u32,
    group: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { delete_group_from_group_impl(_this, parent, group) })
}

unsafe fn delete_group_from_group_impl(_this: *mut c_void, parent: u32, group: u32) -> u32 {
    // B-22: deleting a relation that does not exist is an error,
    // not silent S_OK.
    let hr = with_session(|s| {
        if !s.groups.contains_key(&parent) || !s.groups.contains_key(&group) {
            return hresults::DPERR_INVALIDGROUP.0;
        }
        let Some(g) = s.groups.get_mut(&group) else {
            return hresults::DPERR_INVALIDGROUP.0;
        };
        if g.parent != parent {
            return hresults::DPERR_INVALIDGROUP.0;
        }
        g.parent = 0;
        HResult::S_OK.0
    });
    if hr == HResult::S_OK.0 {
        super::transport::replicate(super::transport::encode_group_parent(parent, group, false));
    }
    hr
}

pub unsafe extern "system" fn enum_groups_in_group(
    _this: *mut c_void,
    group: u32,
    _guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { enum_groups_in_group_impl(_this, group, _guid, callback, ctx, _flags) })
}

unsafe fn enum_groups_in_group_impl(
    _this: *mut c_void,
    group: u32,
    _guid: *const Guid,
    callback: *mut c_void,
    ctx: *mut c_void,
    flags: u32,
) -> u32 {
    let exists = with_session(|s| s.groups.contains_key(&group));
    if !exists {
        return hresults::DPERR_INVALIDGROUP.0;
    }
    let snapshot: Vec<(u32, String, u32, u32)> = with_session(|s| {
        s.groups
            .iter()
            .filter(|(_, g)| g.parent == group)
            .map(|(id, g)| group_snapshot_row(s, *id, g))
            .filter(|(_, _, _, f)| local_remote_match(flags, f & DPPLAYER_LOCAL != 0))
            .collect()
    });
    invoke_name_callbacks(callback, ctx, snapshot)
}

fn read_blob_size(ptr: *mut c_void) -> Option<usize> {
    if ptr.is_null() {
        return None;
    }
    let size = unsafe { std::ptr::read_unaligned(ptr as *const u32) } as usize;
    if size == 0 || size > 16 * 1024 * 1024 {
        None
    } else {
        Some(size)
    }
}

/// B-01: total size of a DPADDRESS chunk list. The first chunk must
/// be DPAID_TotalSize (16-byte GUID + DWORD payload length 4 +
/// DWORD total), exactly as EnumConnections/GetPlayerAddress hand
/// out. (read_blob_size's dwSize interpretation rejected these:
/// the GUID's first dword read as a ~320 MB length.)
fn address_list_size(ptr: *const u8) -> Option<usize> {
    if ptr.is_null() {
        return None;
    }
    let guid = unsafe { std::slice::from_raw_parts(ptr, 16) };
    if guid != win32_abi::guid_bytes(&guids::DPAID_TotalSize) {
        return None;
    }
    let payload_len = unsafe { std::ptr::read_unaligned(ptr.add(16) as *const u32) };
    if payload_len != 4 {
        return None;
    }
    let total = unsafe { std::ptr::read_unaligned(ptr.add(20) as *const u32) } as usize;
    (24..=MAX_COPY_SIZE as usize)
        .contains(&total)
        .then_some(total)
}

// ------------------------------------------ B-20: group connection
// deep copy. The stored form is a packed buffer:
//   "DPXC" | total_len | header_len | 7 x u32 sub-offsets | payload
// Payload = DPLCONNECTION header copy, then deep-copied session
// desc (+name/password strings), player DPNAME (+strings) and
// address bytes. Pointer fields inside the payload hold payload-
// relative offsets; Get rewrites them to the caller's buffer.
// Blobs that do not parse as DPLCONNECTION fall back to the
// legacy raw store (default group connection is a bare DPADDRESS).
const CONN_PACK_MAGIC: &[u8; 4] = b"DPXC";
const CONN_PACK_HDR: usize = 40;

struct ConnLayout {
    header_len: usize,
    desc_field: usize,
    name_field: usize,
    addr_field: usize,
    addr_size_field: usize,
    dpname_len: usize,
}

fn conn_layout() -> ConnLayout {
    let ps = core::mem::size_of::<usize>();
    let desc_field = 8;
    let name_field = 8 + ps;
    let guid_off = name_field + ps;
    let addr_field = guid_off + 16;
    let addr_size_field = addr_field + ps;
    ConnLayout {
        header_len: addr_size_field + 4,
        desc_field,
        name_field,
        addr_field,
        addr_size_field,
        dpname_len: 8 + 2 * ps,
    }
}

#[cfg(test)]
fn conn_read_ptr(buf: &[u8], off: usize) -> usize {
    if core::mem::size_of::<usize>() == 4 {
        get_u32(buf, off) as usize
    } else {
        let mut b = [0u8; 8];
        if off + 8 <= buf.len() {
            b.copy_from_slice(&buf[off..off + 8]);
        }
        u64::from_le_bytes(b) as usize
    }
}

fn conn_put_ptr(buf: &mut [u8], off: usize, v: usize) {
    if core::mem::size_of::<usize>() == 4 {
        if off + 4 <= buf.len() {
            put_u32(buf, off, v as u32);
        }
    } else if off + 8 <= buf.len() {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }
}

unsafe fn conn_read_ptr_at(ptr: *const u8, off: usize) -> usize {
    unsafe { std::ptr::read_unaligned(ptr.add(off) as *const usize) }
}

unsafe fn conn_bounded_cstr(ptr: *const u8) -> Option<Vec<u8>> {
    if ptr.is_null() {
        return None;
    }
    let mut out = Vec::new();
    for i in 0..4096usize {
        let b = unsafe { *ptr.add(i) };
        if b == 0 {
            return Some(out);
        }
        out.push(b);
    }
    None
}

/// Deep-copy a caller DPLCONNECTION into packed storage (B-20).
/// Returns None when the blob does not parse (legacy fallback).
unsafe fn pack_group_connection(conn: *mut c_void) -> Option<Vec<u8>> {
    if conn.is_null() {
        return None;
    }
    let base = conn as *const u8;
    let dw_size = get_u32(unsafe { std::slice::from_raw_parts(base, 4) }, 0) as usize;
    let lay = conn_layout();
    if dw_size < lay.header_len || dw_size > MAX_COPY_SIZE as usize {
        return None;
    }
    let header = copy_in(conn, dw_size as u32)?;
    let ps = core::mem::size_of::<usize>();

    // Session desc (+ name/password strings).
    let desc_ptr = unsafe { conn_read_ptr_at(base, lay.desc_field) } as *const u8;
    let mut desc_block: Option<Vec<u8>> = None;
    let mut desc_name: Option<Vec<u8>> = None;
    let mut desc_pass: Option<Vec<u8>> = None;
    if !desc_ptr.is_null() {
        let dsz = unsafe { std::ptr::read_unaligned(desc_ptr as *const u32) } as usize;
        if dsz < 80 {
            return None;
        }
        let mut d = unsafe { std::slice::from_raw_parts(desc_ptr, 80) }.to_vec();
        let name_p = unsafe { conn_read_ptr_at(desc_ptr, 48) } as *const u8;
        let pass_p = unsafe { conn_read_ptr_at(desc_ptr, 48 + ps) } as *const u8;
        if !name_p.is_null() {
            desc_name = Some(unsafe { conn_bounded_cstr(name_p) }?);
        }
        if !pass_p.is_null() {
            desc_pass = Some(unsafe { conn_bounded_cstr(pass_p) }?);
        }
        conn_put_ptr(&mut d, 48, 0);
        conn_put_ptr(&mut d, 48 + ps, 0);
        desc_block = Some(d);
    }

    // Player DPNAME (+ short/long strings).
    let name_ptr = unsafe { conn_read_ptr_at(base, lay.name_field) } as *const u8;
    let mut dpname_block: Option<Vec<u8>> = None;
    let mut dp_short: Option<Vec<u8>> = None;
    let mut dp_long: Option<Vec<u8>> = None;
    if !name_ptr.is_null() {
        let mut d = unsafe { std::slice::from_raw_parts(name_ptr, lay.dpname_len) }.to_vec();
        let short_p = unsafe { conn_read_ptr_at(name_ptr, 8) } as *const u8;
        let long_p = unsafe { conn_read_ptr_at(name_ptr, 8 + ps) } as *const u8;
        if !short_p.is_null() {
            dp_short = Some(unsafe { conn_bounded_cstr(short_p) }?);
        }
        if !long_p.is_null() {
            dp_long = Some(unsafe { conn_bounded_cstr(long_p) }?);
        }
        conn_put_ptr(&mut d, 8, 0);
        conn_put_ptr(&mut d, 8 + ps, 0);
        dpname_block = Some(d);
    }

    // Address bytes.
    let addr_ptr = unsafe { conn_read_ptr_at(base, lay.addr_field) } as *const u8;
    let addr_size =
        unsafe { std::ptr::read_unaligned(base.add(lay.addr_size_field) as *const u32) } as usize;
    let mut addr_block: Option<Vec<u8>> = None;
    if !addr_ptr.is_null() && addr_size > 0 {
        if addr_size > MAX_COPY_SIZE as usize {
            return None;
        }
        addr_block = Some(unsafe { std::slice::from_raw_parts(addr_ptr, addr_size) }.to_vec());
    }

    // Assemble payload: header | desc | name | pass | dpname |
    // short | long | address. Pointer fields take payload offsets.
    let mut payload = header;
    let mut offs = [0u32; 7]; // desc, desc_name, desc_pass, dpname, short, long, addr
    if let Some(d) = desc_block {
        offs[0] = payload.len() as u32;
        payload.extend_from_slice(&d);
    }
    if let Some(n) = &desc_name {
        offs[1] = payload.len() as u32;
        payload.extend_from_slice(n);
        payload.push(0);
    }
    if let Some(p) = &desc_pass {
        offs[2] = payload.len() as u32;
        payload.extend_from_slice(p);
        payload.push(0);
    }
    if let Some(d) = dpname_block {
        offs[3] = payload.len() as u32;
        payload.extend_from_slice(&d);
    }
    if let Some(s) = &dp_short {
        offs[4] = payload.len() as u32;
        payload.extend_from_slice(s);
        payload.push(0);
    }
    if let Some(l) = &dp_long {
        offs[5] = payload.len() as u32;
        payload.extend_from_slice(l);
        payload.push(0);
    }
    if let Some(a) = &addr_block {
        offs[6] = payload.len() as u32;
        payload.extend_from_slice(a);
    }
    conn_put_ptr(&mut payload, lay.desc_field, offs[0] as usize);
    conn_put_ptr(&mut payload, lay.name_field, offs[3] as usize);
    conn_put_ptr(&mut payload, lay.addr_field, offs[6] as usize);
    if offs[0] != 0 {
        let d = offs[0] as usize;
        conn_put_ptr(&mut payload, d + 48, offs[1] as usize);
        conn_put_ptr(&mut payload, d + 48 + ps, offs[2] as usize);
    }
    if offs[3] != 0 {
        let d = offs[3] as usize;
        conn_put_ptr(&mut payload, d + 8, offs[4] as usize);
        conn_put_ptr(&mut payload, d + 8 + ps, offs[5] as usize);
    }
    let mut stored = Vec::with_capacity(CONN_PACK_HDR + payload.len());
    stored.extend_from_slice(CONN_PACK_MAGIC);
    stored.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    stored.extend_from_slice(&(lay.header_len as u32).to_le_bytes());
    for o in offs {
        stored.extend_from_slice(&o.to_le_bytes());
    }
    stored.extend_from_slice(&payload);
    Some(stored)
}

/// Rewrite packed offsets to absolute pointers into `dst_base`.
fn unpack_group_connection(stored: &[u8], dst_base: usize) -> Option<Vec<u8>> {
    if stored.len() < CONN_PACK_HDR || &stored[0..4] != CONN_PACK_MAGIC {
        return None;
    }
    let total = get_u32(stored, 4) as usize;
    if total == 0 || CONN_PACK_HDR + total > stored.len() {
        return None;
    }
    let mut offs = [0usize; 7];
    for (i, o) in offs.iter_mut().enumerate() {
        *o = get_u32(stored, 12 + i * 4) as usize;
    }
    let lay = conn_layout();
    let ps = core::mem::size_of::<usize>();
    let mut out = stored[CONN_PACK_HDR..CONN_PACK_HDR + total].to_vec();
    let rewrite = |out: &mut [u8], field: usize, off: usize| {
        if off != 0 {
            conn_put_ptr(out, field, dst_base + off);
        }
    };
    rewrite(&mut out, lay.desc_field, offs[0]);
    rewrite(&mut out, lay.name_field, offs[3]);
    rewrite(&mut out, lay.addr_field, offs[6]);
    if offs[0] != 0 {
        rewrite(&mut out, offs[0] + 48, offs[1]);
        rewrite(&mut out, offs[0] + 48 + ps, offs[2]);
    }
    if offs[3] != 0 {
        rewrite(&mut out, offs[3] + 8, offs[4]);
        rewrite(&mut out, offs[3] + 8 + ps, offs[5]);
    }
    Some(out)
}

pub unsafe extern "system" fn get_group_connection_settings(
    _this: *mut c_void,
    _flags: u32,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_group_connection_settings_impl(_this, _flags, id, data, size) })
}

unsafe fn get_group_connection_settings_impl(
    _this: *mut c_void,
    _flags: u32,
    id: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let found = with_session(|s| s.groups.get(&id).map(|g| g.connection.clone()));
    match found {
        Some(bytes) => {
            // B-20: packed deep copies rewrite their pointer fields
            // to the caller's buffer; legacy blobs copy verbatim.
            if bytes.len() >= 4 && &bytes[0..4] == CONN_PACK_MAGIC {
                let total = get_u32(&bytes, 4) as usize;
                let have = unsafe { read_u32(size) }.unwrap_or(0);
                if data.is_null() || (have as usize) < total {
                    // Probe: offsets template is never copied out.
                    let template = bytes[CONN_PACK_HDR..].to_vec();
                    return unsafe { probe_or_copy(data, size, &template) };
                }
                match unpack_group_connection(&bytes, data as *const u8 as usize) {
                    Some(out) => unsafe { probe_or_copy(data, size, &out) },
                    None => HResult::E_INVALIDARG.0,
                }
            } else {
                unsafe { probe_or_copy(data, size, &bytes) }
            }
        }
        None => hresults::DPERR_INVALIDGROUP.0,
    }
}

pub unsafe extern "system" fn set_group_connection_settings(
    _this: *mut c_void,
    _flags: u32,
    id: u32,
    conn: *mut c_void,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { set_group_connection_settings_impl(_this, _flags, id, conn) })
}

unsafe fn set_group_connection_settings_impl(
    _this: *mut c_void,
    _flags: u32,
    id: u32,
    conn: *mut c_void,
) -> u32 {
    // B-20: deep-copy a DPLCONNECTION (desc/name/address) into one
    // packed buffer; fall back to the legacy raw copy when the
    // blob does not parse as DPLCONNECTION.
    let bytes = match unsafe { pack_group_connection(conn) } {
        Some(packed) => packed,
        None => {
            let Some(size) = read_blob_size(conn) else {
                return HResult::E_INVALIDARG.0;
            };
            let Some(raw) = copy_in(conn, size as u32) else {
                return HResult::E_INVALIDARG.0;
            };
            raw
        }
    };
    let ok = with_session(|s| match s.groups.get_mut(&id) {
        Some(g) => {
            g.connection = bytes;
            true
        }
        None => false,
    });
    if ok {
        HResult::S_OK.0
    } else {
        hresults::DPERR_INVALIDGROUP.0
    }
}

pub unsafe extern "system" fn initialize_connection(
    _this: *mut c_void,
    conn: *mut c_void,
    _flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { initialize_connection_impl(_this, conn, _flags) })
}

unsafe fn initialize_connection_impl(_this: *mut c_void, conn: *mut c_void, _flags: u32) -> u32 {
    if conn.is_null() {
        with_session(|s| s.connection_blob.clear());
        return HResult::S_OK.0;
    }
    // B-01: EnumConnections blobs are DPADDRESS chunk lists (size
    // from the DPAID_TotalSize chunk); fall back to the legacy
    // dwSize-prefixed interpretation for hand-built buffers.
    let Some(size) = address_list_size(conn as *const u8).or_else(|| read_blob_size(conn)) else {
        return HResult::E_INVALIDARG.0;
    };
    let Some(bytes) = copy_in(conn, size as u32) else {
        return HResult::E_INVALIDARG.0;
    };
    with_session(|s| s.connection_blob = bytes);
    HResult::S_OK.0
}

pub unsafe extern "system" fn secure_open(
    this: *mut c_void,
    desc: *mut c_void,
    flags: u32,
    _security: *mut c_void,
    _credentials: *mut c_void,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { secure_open_impl(this, desc, flags, _security, _credentials) })
}

unsafe fn secure_open_impl(
    this: *mut c_void,
    desc: *mut c_void,
    flags: u32,
    _security: *mut c_void,
    _credentials: *mut c_void,
) -> u32 {
    // Security descriptors/credentials are accepted and ignored
    // locally (documented Dev simplification); the open itself
    // follows exactly the Open contract.
    unsafe { open(this, desc, flags) }
}

pub unsafe extern "system" fn send_chat_message(
    _this: *mut c_void,
    from: u32,
    to: u32,
    flags: u32,
    chat: *mut c_void,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { send_chat_message_impl(_this, from, to, flags, chat) })
}

unsafe fn send_chat_message_impl(
    _this: *mut c_void,
    from: u32,
    to: u32,
    flags: u32,
    chat: *mut c_void,
) -> u32 {
    if chat.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    // EV-044 (LIM-04): validate dwSize covers the pointer field at
    // offset 8 before reading it. DPCHAT is 12 bytes on the 32-bit
    // ABI (dwSize + dwFlags + pointer); require at least through
    // the pointer field for this build's pointer width.
    let dw_size = unsafe { std::ptr::read_unaligned(chat as *const u32) };
    let need = 8 + core::mem::size_of::<usize>() as u32;
    if dw_size < need {
        return HResult::E_INVALIDARG.0;
    }
    // DPCHAT layout: [dwSize][dwFlags][lpszMessageA pointer] (dplay.h:297).
    let msg_ptr = unsafe { std::ptr::read_unaligned(chat.add(8) as *const usize) } as *const u8;
    if msg_ptr.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let text = unsafe { read_cstr(msg_ptr) };
    // B-21: deliver a DPMSG_CHAT wrapping DPCHAT, from
    // DPID_SYSMSG — receivers parse dwType/idFrom/idTo and find
    // the text at offset 36 (24 DPMSG_CHAT + 12 DPCHAT). Pointer
    // fields are rewritten to the caller's buffer by Receive.
    let to_group = with_session(|s| if s.groups.contains_key(&to) { to } else { 0 });
    let textb = ansi_encode(&text);
    let mut payload = vec![0u8; 36 + textb.len() + 1];
    put_u32(&mut payload, 0, DPSYS_CHAT);
    put_u32(&mut payload, 4, flags);
    put_u32(&mut payload, 8, from);
    put_u32(&mut payload, 12, to);
    put_u32(&mut payload, 16, to_group);
    put_u32(&mut payload, 24, 12); // DPCHAT.dwSize
    put_u32(&mut payload, 28, flags); // DPCHAT.dwFlags
    payload[36..36 + textb.len()].copy_from_slice(&textb);
    let base = payload.as_ptr() as usize;
    put_u32(&mut payload, 20, (base + 24) as u32); // lpChat
    put_u32(&mut payload, 32, (base + 36) as u32); // lpszMessage
    let wire_payload = payload.clone();
    // Queue with from=DPID_SYSMSG (bypasses Send's local-sender
    // rule), but validate the claimed sender/recipient like Send.
    let result = with_session(|s| -> Result<Vec<u32>, u32> {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return Err(hresults::DPERR_UNINITIALIZED.0);
        }
        if !s.players.get(&from).is_some_and(|p| p.local) {
            return Err(hresults::DPERR_INVALIDPLAYER.0);
        }
        if to != 0 && !s.players.contains_key(&to) && !s.groups.contains_key(&to) {
            return Err(hresults::DPERR_INVALIDPLAYER.0);
        }
        let signal = if is_local_recipient(s, from, to) {
            if s.queue.len() >= MAX_QUEUE_MSGS || s.queued_bytes + payload.len() > MAX_QUEUE_BYTES {
                return Err(hresults::DPERR_QUEUEFULL.0);
            }
            let id = s.next_msg_id;
            s.next_msg_id = s.next_msg_id.wrapping_add(1);
            if s.next_msg_id == 0 {
                s.next_msg_id = 1;
            }
            let sig = local_recipients(s, from, to);
            let n = payload.len();
            s.queue.push_back(Msg {
                id,
                from: DPID_SYSMSG,
                to,
                flags,
                priority: 0,
                data: payload,
            });
            s.queued_bytes += n;
            sig
        } else {
            Vec::new()
        };
        Ok(signal)
    });
    match result {
        Ok(signal) => {
            signal_player_events(&signal);
            super::transport::route_outbound(from, to, flags, &wire_payload);
            HResult::S_OK.0
        }
        Err(code) => code,
    }
}

pub unsafe extern "system" fn start_session(_this: *mut c_void, _flags: u32, group: u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { start_session_impl(_this, _flags, group) })
}

unsafe fn start_session_impl(_this: *mut c_void, _flags: u32, group: u32) -> u32 {
    // EV-036: starting a session that was never Opened mutated
    // session_started persistently (same seeding class as EV-033).
    if !with_session(|s| s.state == SessionState::Hosting || s.state == SessionState::Joined) {
        return hresults::DPERR_UNINITIALIZED.0;
    }
    if group != 0 && !with_session(|s| s.groups.contains_key(&group)) {
        return hresults::DPERR_INVALIDGROUP.0;
    }
    with_session(|s| s.session_started = true);
    HResult::S_OK.0
}

pub unsafe extern "system" fn get_group_flags(_this: *mut c_void, id: u32, out: *mut u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_group_flags_impl(_this, id, out) })
}

unsafe fn get_group_flags_impl(_this: *mut c_void, id: u32, out: *mut u32) -> u32 {
    if out.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let found = with_session(|s| s.groups.get(&id).map(|g| g.flags));
    match found {
        Some(v) => {
            unsafe { write_u32(out, v) };
            HResult::S_OK.0
        }
        None => hresults::DPERR_INVALIDGROUP.0,
    }
}

pub unsafe extern "system" fn get_group_parent(_this: *mut c_void, id: u32, out: *mut u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_group_parent_impl(_this, id, out) })
}

unsafe fn get_group_parent_impl(_this: *mut c_void, id: u32, out: *mut u32) -> u32 {
    if out.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let found = with_session(|s| s.groups.get(&id).map(|g| g.parent));
    match found {
        Some(v) => {
            unsafe { write_u32(out, v) };
            HResult::S_OK.0
        }
        None => hresults::DPERR_INVALIDGROUP.0,
    }
}

pub unsafe extern "system" fn get_group_owner(_this: *mut c_void, id: u32, out: *mut u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_group_owner_impl(_this, id, out) })
}

unsafe fn get_group_owner_impl(_this: *mut c_void, id: u32, out: *mut u32) -> u32 {
    if out.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let found = with_session(|s| s.groups.get(&id).map(|g| g.owner));
    match found {
        Some(v) => {
            unsafe { write_u32(out, v) };
            HResult::S_OK.0
        }
        None => hresults::DPERR_INVALIDGROUP.0,
    }
}

pub unsafe extern "system" fn set_group_owner(_this: *mut c_void, id: u32, owner: u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { set_group_owner_impl(_this, id, owner) })
}

unsafe fn set_group_owner_impl(_this: *mut c_void, id: u32, owner: u32) -> u32 {
    let old = with_session(|s| match s.groups.get_mut(&id) {
        Some(g) => {
            let old = g.owner;
            g.owner = owner;
            Some(old)
        }
        None => None,
    });
    match old {
        Some(old_owner) => {
            super::transport::replicate(super::transport::encode_group_owner(id, owner, old_owner));
            HResult::S_OK.0
        }
        None => hresults::DPERR_INVALIDGROUP.0,
    }
}

pub unsafe extern "system" fn get_player_account(
    _this: *mut c_void,
    id: u32,
    _flags: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_player_account_impl(_this, id, _flags, data, size) })
}

unsafe fn get_player_account_impl(
    _this: *mut c_void,
    id: u32,
    _flags: u32,
    data: *mut c_void,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let found = with_session(|s| s.players.get(&id).map(|p| p.account.clone()));
    match found {
        Some(bytes) => unsafe { probe_or_copy(data, size, &bytes) },
        None => hresults::DPERR_INVALIDPLAYER.0,
    }
}

pub unsafe extern "system" fn get_player_flags(_this: *mut c_void, id: u32, out: *mut u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_player_flags_impl(_this, id, out) })
}

unsafe fn get_player_flags_impl(_this: *mut c_void, id: u32, out: *mut u32) -> u32 {
    if out.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let found = with_session(|s| s.players.get(&id).map(|p| p.flags));
    match found {
        Some(v) => {
            unsafe { write_u32(out, v) };
            HResult::S_OK.0
        }
        None => hresults::DPERR_INVALIDPLAYER.0,
    }
}

pub unsafe extern "system" fn get_message_queue(
    _this: *mut c_void,
    from: u32,
    to: u32,
    _flags: u32,
    out_max: *mut u32,
    out_num: *mut u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { get_message_queue_impl(_this, from, to, _flags, out_max, out_num) })
}

unsafe fn get_message_queue_impl(
    _this: *mut c_void,
    from: u32,
    to: u32,
    flags: u32,
    out_msgs: *mut u32,
    out_bytes: *mut u32,
) -> u32 {
    // B-15: header order is (lpdwNumMsgs, lpdwNumBytes) — counts
    // and payload bytes of queued messages matching from/to.
    // DPMESSAGEQUEUE_SEND asks about the (untracked) send queue:
    // report zeroes rather than the receive counts.
    if out_msgs.is_null() && out_bytes.is_null() {
        return HResult::E_INVALIDARG.0;
    }
    let (msgs, bytes) = if flags & 0x1 != 0 && flags & 0x2 == 0 {
        (0u32, 0u32)
    } else {
        with_session(|s| {
            s.queue
                .iter()
                .filter(|m| (from == 0 || m.from == from) && (to == 0 || m.to == to))
                .fold((0u32, 0u32), |(n, b), m| {
                    (n + 1, b.saturating_add(m.data.len() as u32))
                })
        })
    };
    unsafe {
        write_u32(out_msgs, msgs);
        write_u32(out_bytes, bytes);
    }
    HResult::S_OK.0
}

fn cancel_by_id(msg_id: u32) -> u32 {
    let removed = with_session(|s| {
        if let Some(pos) = s.queue.iter().position(|m| m.id == msg_id) {
            let m = s.queue.remove(pos);
            if let Some(m) = m {
                s.queued_bytes -= m.data.len();
            }
            true
        } else {
            false
        }
    });
    if removed {
        HResult::S_OK.0
    } else {
        hresults::DPERR_UNKNOWNMESSAGE.0
    }
}

pub unsafe extern "system" fn cancel_message(_this: *mut c_void, msg_id: u32, _flags: u32) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { cancel_message_impl(_this, msg_id, _flags) })
}

unsafe fn cancel_message_impl(_this: *mut c_void, msg_id: u32, _flags: u32) -> u32 {
    cancel_by_id(msg_id)
}

pub unsafe extern "system" fn cancel_priority(
    _this: *mut c_void,
    min_priority: u32,
    max_priority: u32,
    flags: u32,
) -> u32 {
    // Panic containment (EV-034, REQ-ABI-005): vtable slots are
    // entry points too — never unwind across the ABI boundary.
    catch_ffi(|| unsafe { cancel_priority_impl(_this, min_priority, max_priority, flags) })
}

unsafe fn cancel_priority_impl(
    _this: *mut c_void,
    _min_priority: u32,
    _max_priority: u32,
    _flags: u32,
) -> u32 {
    // B-08: header is CancelPriority(dwMinPriority, dwMaxPriority,
    // dwFlags) — a priority range over *pending sends*. Sends here
    // transmit immediately (no pending-send queue; reliable
    // delivery is DPX1-v2 scope), so there is nothing to cancel and
    // received messages must never be touched. (Previously the
    // min-priority was treated as a message ID and deleted an
    // unrelated queued message.) CancelMessage cancels a queued
    // loopback message by SendEx ID.
    let _ = _this;
    HResult::S_OK.0
}

// ------------------------------------------ Phase 11: transport helpers

/// Current session application GUID (host-side DISCOVER filtering).
pub(crate) fn application_guid() -> Guid {
    with_session(|s| s.application_guid)
}

pub(crate) fn session_password() -> Vec<u8> {
    // B-14: wire bytes are the original CP1252 password bytes.
    with_session(|s| ansi_encode(&s.password))
}

pub(crate) fn is_hosting() -> bool {
    with_session(|s| s.state == SessionState::Hosting)
}

/// B-03: record the host-assigned player ID from JOIN_ACK; the
/// first local CreatePlayer consumes it (see create_player_impl).
pub(crate) fn set_assigned_id(id: u32) {
    if id != 0 {
        with_session(|s| s.assigned_player_id = Some(id));
    }
}

/// Roster membership probe for slot18/19 player-existence semantics
/// (oracle differential EV-053: Microsoft returns errors for
/// nonexistent player ids instead of catalogue defaults).
pub(crate) fn player_exists(id: u32) -> bool {
    with_session(|s| s.players.contains_key(&id))
}

/// Truncate a remote-supplied name at the first NUL. Names arrive as
/// length-prefixed wire bytes and may contain interior NULs; stored
/// verbatim they read differently through C-string consumers
/// (EnumPlayers CString, GetPlayerName) than through the account blob.
/// Hunt 2026-12-12 (EV-033).
fn sanitize_remote_name(name: String) -> String {
    let mut name = match name.find('\0') {
        Some(pos) => name[..pos].to_string(),
        None => name,
    };
    if name.len() > MAX_REMOTE_NAME_BYTES {
        let mut end = MAX_REMOTE_NAME_BYTES;
        while end > 0 && !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
    }
    name
}

/// True when walking parents up from `parent` reaches `group`
/// (or cycles): used to reject remote reparenting that would
/// create a cycle, mirroring the local EV-033 guard.
fn remote_parent_chain_bad(s: &SessionInner, parent: u32, group: u32) -> bool {
    let mut cur = parent;
    for _ in 0..=s.groups.len() {
        if cur == 0 {
            return false;
        }
        if cur == group {
            return true;
        }
        match s.groups.get(&cur) {
            Some(g) => cur = g.parent,
            None => return false,
        }
    }
    true
}

fn remote_parent_allowed(s: &SessionInner, group: u32, parent: u32) -> bool {
    parent == 0 || !remote_parent_chain_bad(s, parent, group)
}

pub(crate) fn enqueue_inbound(from: u32, to: u32, flags: u32, data: Vec<u8>) {
    // B-02: queue only when a local player is the recipient (the
    // host must not keep peer-to-peer traffic it merely relays).
    let signal = with_session(|s| -> Vec<u32> {
        // Drop late remote packets after Close/reset instead of
        // seeding the next session's queue (bug hunt EV-030).
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return Vec::new();
        }
        if !is_local_recipient(s, from, to) {
            return Vec::new();
        }
        // EV-055: a flooding peer must not grow the queue without
        // bound; drop newest beyond the caps (remote senders get
        // no error channel — dropping is the transport contract).
        if s.queue.len() >= MAX_QUEUE_MSGS || s.queued_bytes + data.len() > MAX_QUEUE_BYTES {
            return Vec::new();
        }
        let signal = local_recipients(s, from, to);
        let id = s.next_msg_id;
        s.next_msg_id = s.next_msg_id.wrapping_add(1);
        if s.next_msg_id == 0 {
            s.next_msg_id = 1;
        }
        let n = data.len();
        s.queue.push_back(Msg {
            id,
            from,
            to,
            flags,
            priority: 0,
            data,
        });
        s.queued_bytes += n;
        signal
    });
    signal_player_events(&signal);
}

pub(crate) fn add_remote_player(name: String) -> u32 {
    let name = sanitize_remote_name(name);
    let account = ansi_encode(&name);
    let wire_name = name.clone();
    let created = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return None;
        }
        if s.flags & (DPSESSION_NEWPLAYERSDISABLED | DPSESSION_JOINDISABLED) != 0 {
            return None;
        }
        if !can_add_remote_player(s) {
            return None; // host suppresses JOIN_ACK when id == 0 (B1)
        }
        if s.players.len() + s.groups.len() >= MAX_REMOTE_ENTITIES {
            return None;
        }
        let id = s.alloc_id();
        if id == 0 {
            return None; // EV-045: exhausted (host suppresses JOIN_ACK)
        }
        s.players.insert(
            id,
            PlayerInfo {
                name,
                data: Vec::new(),
                flags: 0,
                account,
                local: false,
                event: 0,
            },
        );
        Some(id)
    });
    match created {
        Some(id) => {
            // B-05: the host app learns about the join via Receive.
            queue_sysmsg(sysmsg_create(
                DPPLAYERTYPE_PLAYER,
                id,
                &wire_name,
                &[],
                0,
                0,
                entity_count(),
            ));
            id
        }
        None => 0,
    }
}

pub(crate) fn remove_player(id: u32) {
    let snap = with_session(|s| {
        // State guard (EV-034, same pattern as EV-030 enqueue): a late
        // LEAVE processed after Close/reopen must not evict a player
        // belonging to the next session.
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return None;
        }
        let p = s.players.remove(&id)?;
        let parent = s
            .groups
            .iter()
            .find(|(_, g)| g.members.contains(&id))
            .map(|(gid, _)| *gid)
            .unwrap_or(0);
        scrub_player_from_groups(s, id);
        Some((p.name.clone(), p.data.clone(), p.flags, parent))
    });
    if let Some((n, d, f, parent)) = snap {
        queue_sysmsg(sysmsg_destroy(DPPLAYERTYPE_PLAYER, id, &n, &d, parent, f));
    }
}

/// (id, name) snapshot for JOIN_ACK rosters (bug 1.2 fix).
pub(crate) fn player_roster() -> Vec<(u32, String)> {
    with_session(|s| {
        s.players
            .iter()
            .map(|(id, p)| (*id, p.name.clone()))
            .collect()
    })
}

/// Insert or refresh a remote player by its host-assigned ID.
pub(crate) fn insert_player_with_id(id: u32, name: String) {
    // EV-036: id 0 is the DPID_ALLPLAYERS sentinel, never a real
    // player — a roster entry claiming it must not create an entry.
    if id == 0 {
        return;
    }
    let name = sanitize_remote_name(name);
    enum Outcome {
        Created,
        Renamed(String),
        Unchanged,
        Ignored,
    }
    let outcome = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return Outcome::Ignored;
        }
        // Player and group IDs share one namespace (alloc_id checks
        // both maps). Reject conflicting remote roster entries too.
        if !s.players.contains_key(&id) && s.groups.contains_key(&id) {
            return Outcome::Ignored;
        }
        match s.players.get_mut(&id) {
            Some(p) => {
                if p.name == name {
                    Outcome::Unchanged
                } else {
                    p.name = name.clone();
                    p.account = ansi_encode(&name);
                    Outcome::Renamed(name)
                }
            }
            None => {
                s.players.insert(
                    id,
                    PlayerInfo {
                        account: ansi_encode(&name),
                        name,
                        data: Vec::new(),
                        flags: 0,
                        local: false,
                        event: 0,
                    },
                );
                Outcome::Created
            }
        }
    });
    match outcome {
        Outcome::Created => {
            let n = with_session(|s| s.players.get(&id).map(|p| p.name.clone()));
            if let Some(n) = n {
                queue_sysmsg(sysmsg_create(
                    DPPLAYERTYPE_PLAYER,
                    id,
                    &n,
                    &[],
                    0,
                    0,
                    entity_count(),
                ));
            }
        }
        Outcome::Renamed(n) => {
            queue_sysmsg(sysmsg_set_name(DPPLAYERTYPE_PLAYER, id, &n));
        }
        _ => {}
    }
}

/// Rename an existing player (remote name updates, bug 3.1 fix).
pub(crate) fn rename_player(id: u32, name: String) -> bool {
    let name = sanitize_remote_name(name);
    let changed = with_session(|s| {
        // State guard (EV-034): a late NAME_UPDATE after Close/reopen
        // must not rename a player belonging to the next session.
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return false;
        }
        if let Some(p) = s.players.get_mut(&id) {
            if p.name == name {
                return false;
            }
            p.account = ansi_encode(&name);
            p.name = name.clone();
            true
        } else {
            false
        }
    });
    if changed {
        queue_sysmsg(sysmsg_set_name(DPPLAYERTYPE_PLAYER, id, &name));
    }
    changed
}

/// This endpoint's joined player ID for LEAVE packets (bug 2.4 fix,
/// B-17): the host-assigned ID when known (works even before
/// CreatePlayer), else the smallest non-host player ID while
/// Joined, else 0. The host resolves LEAVE by sender address, so
/// stop() always sends it while Joined.
pub(crate) fn leave_id() -> u32 {
    with_session(|s| {
        if s.state != SessionState::Joined {
            return 0;
        }
        if let Some(a) = s.assigned_player_id {
            return a;
        }
        s.players
            .keys()
            .filter(|id| **id != 1)
            .min()
            .copied()
            .unwrap_or(0)
    })
}

// ------------------------------------------ B-05: system messages
//
// Layouts are the dplay.h DPMSG_* structures at 32-bit ABI offsets
// with data/name bytes trailing the fixed part; pointer fields
// hold this allocation's base+offset and are rewritten to the
// caller's buffer by fixup_message_pointers on Receive.
// System messages are generated only for *remote-originated*
// changes (the local creator already knows its own objects, and
// the oracle harness counts depend on that).

fn sysmsg_create(
    ptype: u32,
    id: u32,
    name: &str,
    data: &[u8],
    parent: u32,
    flags: u32,
    current: u32,
) -> Vec<u8> {
    let nameb = ansi_encode(name);
    let mut v = vec![0u8; 48 + data.len() + 2 * (nameb.len() + 1)];
    put_u32(&mut v, 0, DPSYS_CREATEPLAYERORGROUP);
    put_u32(&mut v, 4, ptype);
    put_u32(&mut v, 8, id);
    put_u32(&mut v, 12, current);
    put_u32(&mut v, 20, data.len() as u32);
    put_u32(&mut v, 24, 16); // dpnName.dwSize
    put_u32(&mut v, 40, parent);
    put_u32(&mut v, 44, flags);
    v[48..48 + data.len()].copy_from_slice(data);
    let short_off = 48 + data.len();
    v[short_off..short_off + nameb.len()].copy_from_slice(&nameb);
    let long_off = short_off + nameb.len() + 1;
    v[long_off..long_off + nameb.len()].copy_from_slice(&nameb);
    let base = v.as_ptr() as usize;
    put_u32(&mut v, 16, (base + 48) as u32);
    put_u32(&mut v, 32, (base + short_off) as u32);
    put_u32(&mut v, 36, (base + long_off) as u32);
    v
}

fn sysmsg_destroy(
    ptype: u32,
    id: u32,
    name: &str,
    data: &[u8],
    parent: u32,
    flags: u32,
) -> Vec<u8> {
    let nameb = ansi_encode(name);
    let mut v = vec![0u8; 52 + data.len() + 2 * (nameb.len() + 1)];
    put_u32(&mut v, 0, DPSYS_DESTROYPLAYERORGROUP);
    put_u32(&mut v, 4, ptype);
    put_u32(&mut v, 8, id);
    put_u32(&mut v, 16, 0); // dwLocalDataSize (none tracked separately)
    put_u32(&mut v, 24, data.len() as u32); // dwRemoteDataSize
    put_u32(&mut v, 28, 16);
    put_u32(&mut v, 44, parent);
    put_u32(&mut v, 48, flags);
    v[52..52 + data.len()].copy_from_slice(data);
    let short_off = 52 + data.len();
    v[short_off..short_off + nameb.len()].copy_from_slice(&nameb);
    let long_off = short_off + nameb.len() + 1;
    v[long_off..long_off + nameb.len()].copy_from_slice(&nameb);
    let base = v.as_ptr() as usize;
    put_u32(&mut v, 12, (base + 52) as u32);
    put_u32(&mut v, 20, (base + 52) as u32);
    put_u32(&mut v, 36, (base + short_off) as u32);
    put_u32(&mut v, 40, (base + long_off) as u32);
    v
}

fn sysmsg_set_data(ptype: u32, id: u32, data: &[u8]) -> Vec<u8> {
    let mut v = vec![0u8; 20 + data.len()];
    put_u32(&mut v, 0, DPSYS_SETPLAYERORGROUPDATA);
    put_u32(&mut v, 4, ptype);
    put_u32(&mut v, 8, id);
    put_u32(&mut v, 16, data.len() as u32);
    v[20..20 + data.len()].copy_from_slice(data);
    let base = v.as_ptr() as usize;
    put_u32(&mut v, 12, (base + 20) as u32);
    v
}

fn sysmsg_set_name(ptype: u32, id: u32, name: &str) -> Vec<u8> {
    let nameb = ansi_encode(name);
    let mut v = vec![0u8; 28 + 2 * (nameb.len() + 1)];
    put_u32(&mut v, 0, DPSYS_SETPLAYERORGROUPNAME);
    put_u32(&mut v, 4, ptype);
    put_u32(&mut v, 8, id);
    put_u32(&mut v, 12, 16);
    v[28..28 + nameb.len()].copy_from_slice(&nameb);
    let long_off = 28 + nameb.len() + 1;
    v[long_off..long_off + nameb.len()].copy_from_slice(&nameb);
    let base = v.as_ptr() as usize;
    put_u32(&mut v, 20, (base + 28) as u32);
    put_u32(&mut v, 24, (base + long_off) as u32);
    v
}

fn sysmsg_pair(ty: u32, a: u32, b: u32) -> Vec<u8> {
    let mut v = vec![0u8; 12];
    put_u32(&mut v, 0, ty);
    put_u32(&mut v, 4, a);
    put_u32(&mut v, 8, b);
    v
}

fn queue_sysmsg_locked(s: &mut SessionInner, data: Vec<u8>) -> bool {
    if s.queue.len() >= MAX_QUEUE_MSGS || s.queued_bytes + data.len() > MAX_QUEUE_BYTES {
        return false;
    }
    let id = s.next_msg_id;
    s.next_msg_id = s.next_msg_id.wrapping_add(1);
    if s.next_msg_id == 0 {
        s.next_msg_id = 1;
    }
    let n = data.len();
    s.queue.push_back(Msg {
        id,
        from: DPID_SYSMSG,
        to: 0,
        flags: 0,
        priority: 0,
        data,
    });
    s.queued_bytes += n;
    true
}

fn queue_sysmsg(data: Vec<u8>) {
    with_session(|s| {
        if s.state == SessionState::Hosting || s.state == SessionState::Joined {
            let _ = queue_sysmsg_locked(s, data);
        }
    });
}

fn entity_count() -> u32 {
    with_session(|s| (s.players.len() + s.groups.len()) as u32)
}

/// B-17/B-05: HOST_CLOSED from the host becomes DPMSG_SESSIONLOST
/// and the session is marked Closed (queue retained for one
/// final Receive of the SESSIONLOST message).
pub(crate) fn note_session_lost() {
    let signal = with_session(|s| -> Vec<u32> {
        if s.state != SessionState::Joined && s.state != SessionState::Hosting {
            return Vec::new();
        }
        let sig = local_recipients(s, DPID_SYSMSG, 0);
        s.state = SessionState::Closed;
        let mut v = vec![0u8; 4];
        put_u32(&mut v, 0, DPSYS_SESSIONLOST);
        let _ = queue_sysmsg_locked(s, v);
        sig
    });
    signal_player_events(&signal);
}

pub(crate) fn apply_remote_player_data(id: u32, data: Vec<u8>) -> bool {
    let wire = data.clone();
    let changed = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return false;
        }
        match s.players.get_mut(&id) {
            Some(p) => {
                let changed = p.data != data;
                if changed {
                    p.data = data;
                }
                changed
            }
            None => false,
        }
    });
    if changed {
        queue_sysmsg(sysmsg_set_data(DPPLAYERTYPE_PLAYER, id, &wire));
    }
    changed
}

pub(crate) fn insert_group_with_id(
    id: u32,
    parent: u32,
    owner: u32,
    flags: u32,
    name: String,
    data: Vec<u8>,
    sender: u32,
) -> Option<u32> {
    if id == 0 {
        return None;
    }
    let name = sanitize_remote_name(name);
    enum Out {
        Created,
        NameChanged,
        DataChanged,
        Unchanged,
        Ignored,
    }
    let (out, eff_parent) = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return (Out::Ignored, None);
        }
        // Ownership (bug hunt 2): a peer sender (nonzero) may only
        // create a group it owns and only update its own groups.
        // Sender 0 is the authoritative host path (poll_inbound).
        let existing = s.groups.get(&id).map(|g| (g.owner, g.parent));
        let eff_parent = match existing {
            Some((cur_owner, cur_parent)) => {
                // Ownership transfers use GROUP_OWNER. A stale or forged
                // GROUP_ADD must not change the owner as a side effect.
                if sender != 0 && (cur_owner != sender || owner != cur_owner) {
                    return (Out::Ignored, None);
                }
                if remote_parent_allowed(s, id, parent) {
                    parent
                } else {
                    cur_parent
                }
            }
            None => {
                if sender != 0 && owner != sender {
                    return (Out::Ignored, None);
                }
                // Keep the shared player/group ID namespace intact
                // when applying remote group creation packets.
                if s.players.contains_key(&id) {
                    return (Out::Ignored, None);
                }
                if s.players.len() + s.groups.len() >= MAX_REMOTE_ENTITIES {
                    return (Out::Ignored, None);
                }
                if remote_parent_allowed(s, id, parent) {
                    parent
                } else {
                    0
                }
            }
        };
        let out = match s.groups.get_mut(&id) {
            Some(g) => {
                let nc = g.name != name;
                let dc = g.data != data;
                g.parent = eff_parent;
                g.owner = owner;
                g.flags = flags;
                g.name = name;
                g.data = data;
                if nc {
                    Out::NameChanged
                } else if dc {
                    Out::DataChanged
                } else {
                    Out::Unchanged
                }
            }
            None => {
                s.groups.insert(
                    id,
                    GroupInfo {
                        name,
                        data,
                        parent: eff_parent,
                        members: std::collections::BTreeSet::new(),
                        owner,
                        flags,
                        connection: connection_blob(&guids::DPSPGUID_TCPIP),
                    },
                );
                Out::Created
            }
        };
        (out, Some(eff_parent))
    });
    let snap = with_session(|s| {
        s.groups
            .get(&id)
            .map(|g| (g.name.clone(), g.data.clone(), g.parent, g.flags))
    });
    if let Some((n, d, p, f)) = snap {
        match out {
            Out::Created => queue_sysmsg(sysmsg_create(
                DPPLAYERTYPE_GROUP,
                id,
                &n,
                &d,
                p,
                f,
                entity_count(),
            )),
            Out::NameChanged => queue_sysmsg(sysmsg_set_name(DPPLAYERTYPE_GROUP, id, &n)),
            Out::DataChanged => queue_sysmsg(sysmsg_set_data(DPPLAYERTYPE_GROUP, id, &d)),
            _ => {}
        }
    }
    eff_parent
}

pub(crate) fn remove_group_remote(id: u32, sender: u32) -> Option<(String, Vec<u8>, u32, u32)> {
    let snap = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return None;
        }
        // Ownership (bug hunt 2): a peer may delete only its own group.
        if sender != 0 && s.groups.get(&id).map(|g| g.owner) != Some(sender) {
            return None;
        }
        let dead = s.groups.remove(&id)?;
        let new_parent = dead.parent;
        for g in s.groups.values_mut() {
            if g.parent == id {
                g.parent = new_parent;
            }
        }
        Some((
            dead.name.clone(),
            dead.data.clone(),
            dead.parent,
            dead.flags,
        ))
    });
    let result = snap.clone();
    if let Some((n, d, p, f)) = result {
        queue_sysmsg(sysmsg_destroy(DPPLAYERTYPE_GROUP, id, &n, &d, p, f));
    }
    snap
}

pub(crate) fn apply_remote_group_data(id: u32, data: Vec<u8>, sender: u32) -> bool {
    let changed = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return false;
        }
        match s.groups.get_mut(&id) {
            Some(g) => {
                if sender != 0 && g.owner != sender {
                    return false;
                }
                let c = g.data != data;
                if c {
                    g.data = data;
                }
                c
            }
            None => false,
        }
    });
    if changed {
        let cur = with_session(|s| {
            s.groups
                .get(&id)
                .map(|g| g.data.clone())
                .unwrap_or_default()
        });
        queue_sysmsg(sysmsg_set_data(DPPLAYERTYPE_GROUP, id, &cur));
    }
    changed
}

pub(crate) fn apply_remote_group_name(id: u32, name: String, sender: u32) -> bool {
    let name = sanitize_remote_name(name);
    let changed = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return false;
        }
        match s.groups.get_mut(&id) {
            Some(g) => {
                if sender != 0 && g.owner != sender {
                    return false;
                }
                let c = g.name != name;
                if c {
                    g.name = name.clone();
                }
                c
            }
            None => false,
        }
    });
    if changed {
        queue_sysmsg(sysmsg_set_name(DPPLAYERTYPE_GROUP, id, &name));
    }
    changed
}

pub(crate) fn apply_remote_group_member(group: u32, player: u32, add: bool, sender: u32) -> bool {
    let changed = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return false;
        }
        // Bug hunt 2: only the group owner (or the authoritative
        // host path, sender 0) may change membership, and peer
        // adds require an existing player (never the 0 sentinel).
        // The host path keeps accepting adds for a not-yet-created
        // local player ID, matching pre-fix replication timing.
        let player_ok = sender == 0 || !add || (player != 0 && s.players.contains_key(&player));
        let Some(g) = s.groups.get_mut(&group) else {
            return false;
        };
        if (sender != 0 && g.owner != sender) || !player_ok {
            return false;
        }
        if add {
            g.members.insert(player)
        } else {
            g.members.remove(&player)
        }
    });
    if changed {
        queue_sysmsg(sysmsg_pair(
            if add {
                DPSYS_ADDPLAYERTOGROUP
            } else {
                DPSYS_DELETEPLAYERFROMGROUP
            },
            group,
            player,
        ));
    }
    changed
}

pub(crate) fn apply_remote_group_parent(parent: u32, group: u32, add: bool, sender: u32) -> bool {
    let changed = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return false;
        }
        if !s.groups.contains_key(&parent) {
            return false;
        }
        // Bug hunt 2: only the group owner (or authoritative host)
        // may reparent, and never into its own subtree (EV-033).
        let parent_ok = !add || remote_parent_allowed(s, group, parent);
        match s.groups.get_mut(&group) {
            Some(g) => {
                if (sender != 0 && g.owner != sender) || !parent_ok {
                    return false;
                }
                if add {
                    let c = g.parent != parent;
                    g.parent = parent;
                    c
                } else if g.parent == parent {
                    g.parent = 0;
                    true
                } else {
                    false
                }
            }
            None => false,
        }
    });
    if changed {
        queue_sysmsg(sysmsg_pair(
            if add {
                DPSYS_ADDGROUPTOGROUP
            } else {
                DPSYS_DELETEGROUPFROMGROUP
            },
            parent,
            group,
        ));
    }
    changed
}

pub(crate) fn group_owner_of(group: u32) -> u32 {
    with_session(|s| s.groups.get(&group).map(|g| g.owner).unwrap_or(0))
}

pub(crate) fn apply_remote_group_owner(group: u32, new_owner: u32, sender: u32) -> bool {
    let old = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return None;
        }
        let g = s.groups.get_mut(&group)?;
        // Bug hunt 2: only the current owner (or the authoritative
        // host path, sender 0) may transfer group ownership.
        if sender != 0 && g.owner != sender {
            return None;
        }
        let old = g.owner;
        g.owner = new_owner;
        Some(old)
    });
    match old {
        Some(old_owner) if old_owner != new_owner => {
            let mut v = vec![0u8; 16];
            put_u32(&mut v, 0, DPSYS_SETGROUPOWNER);
            put_u32(&mut v, 4, group);
            put_u32(&mut v, 8, new_owner);
            put_u32(&mut v, 12, old_owner);
            queue_sysmsg(v);
            true
        }
        _ => false,
    }
}

pub(crate) fn current_desc_blob() -> Option<Vec<u8>> {
    let snap = with_session(|s| {
        if s.state != SessionState::Hosting && s.state != SessionState::Joined {
            return None;
        }
        Some((
            s.session_guid,
            s.application_guid,
            s.flags,
            s.max_players,
            s.players.len() as u32,
            s.session_name.clone(),
        ))
    })?;
    let (inst, app, sflags, maxp, cur, sname) = snap;
    Some(build_desc_blob(&inst, &app, sflags, maxp, cur, &sname))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Session tests share the one global SessionInner and reset its
    /// state; run them serially or they reset each other mid-test
    /// (caught by Windows CI, EV-034: add_remote_player returned a
    /// Hosting-allocated id inside the Idle-guard assert).
    static SESSION_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn session_test_guard() -> std::sync::MutexGuard<'static, ()> {
        SESSION_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn copy_in_caps_oversized_claims() {
        let mut buf = [7u8; 8];
        let p = buf.as_mut_ptr() as *mut c_void;
        // Bogus 17 MiB claim against an 8-byte buffer: rejected by the
        // cap before any read (EV-030).
        assert!(copy_in(p, 17 * 1024 * 1024).is_none());
        assert_eq!(copy_in(p, 3).unwrap(), vec![7, 7, 7]);
        assert!(copy_in(std::ptr::null_mut(), 3).is_none());
        assert_eq!(copy_in(std::ptr::null_mut(), 0).unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn destroy_player_forgets_transport_peer() {
        // EV-039: DestroyPlayer removed the session player but left
        // the transport peer mapping, so later packets from that
        // address resolved to the destroyed id (phantom sender)
        // and a re-JOIN resurrected the dead id instead of
        // allocating a fresh one. LEAVE already forgot the peer;
        // DestroyPlayer must too.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let id = add_remote_player("Peer".to_string());
        assert!(id > 1);
        let addr: std::net::SocketAddr = "127.0.0.1:50099".parse().unwrap();
        crate::transport::test_insert_peer(id, addr);
        assert!(crate::transport::test_has_peer(id));
        let hr = unsafe { destroy_player(std::ptr::null_mut(), id) };
        assert_eq!(hr, HResult::S_OK.0);
        assert!(!crate::transport::test_has_peer(id));
        with_session(|s| assert!(!s.players.contains_key(&id)));
    }

    #[test]
    fn open_join_failure_rolls_back() {
        // EV-040: Open(JOIN) ignored join_host()'s result — it
        // returned S_OK and stayed Joined (with a phantom host
        // player) even when no host ACKed. Failure must roll back
        // to Idle and return DPERR_CONNECTIONLOST.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Idle));
        crate::transport::stop();
        let desc = DpSessionDesc2 {
            dw_size: 80,
            dw_flags: 0,
            guid_instance: Guid::ZERO,
            guid_application: Guid::ZERO,
            dw_max_players: 0,
            dw_current_players: 0,
            session_name: std::ptr::null_mut(),
            password: std::ptr::null_mut(),
            dw_reserved1: 0,
            dw_reserved2: 0,
            dw_user1: 0,
            dw_user2: 0,
            dw_user3: 0,
            dw_user4: 0,
        };
        let hr = unsafe {
            open_impl(
                std::ptr::null_mut(),
                &desc as *const DpSessionDesc2 as *mut c_void,
                0x0000_0001, // DPOPEN_JOIN
            )
        };
        assert_eq!(hr, hresults::DPERR_NOSESSIONS.0);
        with_session(|s| {
            assert!(s.state == SessionState::Idle);
            assert!(s.players.is_empty());
        });
    }

    #[test]
    fn send_chat_message_validates_dwsize() {
        // EV-044 (LIM-04): DPCHAT.dwSize was never checked; the
        // pointer field at offset 8 was read even when the declared
        // struct size did not include it.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let text = b"hi\0";
        let mut buf = vec![0u8; 16];
        let pbytes = (text.as_ptr() as usize).to_le_bytes();
        buf[8..8 + pbytes.len()].copy_from_slice(&pbytes);
        // dwSize=4: pointer field outside declared struct -> reject.
        buf[0..4].copy_from_slice(&4u32.to_le_bytes());
        let hr = unsafe {
            send_chat_message_impl(
                std::ptr::null_mut(),
                1,
                0,
                0,
                buf.as_mut_ptr() as *mut c_void,
            )
        };
        assert_eq!(hr, HResult::E_INVALIDARG.0);
        // dwSize covering the pointer field: accepted and queued.
        // (Addressed to self: a broadcast from the only local
        // player is not echoed back — B-02 delivery model.)
        let need = (8 + core::mem::size_of::<usize>()) as u32;
        buf[0..4].copy_from_slice(&need.to_le_bytes());
        let hr = unsafe {
            send_chat_message_impl(
                std::ptr::null_mut(),
                1,
                1,
                0,
                buf.as_mut_ptr() as *mut c_void,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        with_session(|s| assert_eq!(s.queue.len(), 1));
    }

    #[test]
    fn send_oversize_remote_returns_sendtoobig() {
        // EV-046 (BUG-03/RISK-003): payloads over the DPX1 datagram
        // cap were queued locally, dropped by route_outbound, and
        // still reported S_OK — silent loss. With transport active
        // they must return DPERR_SENDTOOBIG and not queue.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        crate::transport::test_set_socket(sock);
        let big = vec![b'x'; crate::transport::MAX_REMOTE_DATA + 1];
        let hr = send_impl(1, 0, 0, big.as_ptr() as *mut c_void, big.len() as u32);
        assert_eq!(hr, hresults::DPERR_SENDTOOBIG.0);
        with_session(|s| assert!(s.queue.is_empty()));
        crate::transport::stop();
    }

    #[test]
    fn alloc_id_bounded_exhaustion_returns_zero() {
        // EV-045 (RISK-012): exhaustion is a fallible 0, not a panic.
        let _g = session_test_guard();
        with_session(|s| {
            s.reset(SessionState::Idle);
            s.players.insert(
                1,
                PlayerInfo {
                    name: "One".to_string(),
                    data: Vec::new(),
                    flags: 0,
                    account: Vec::new(),
                    local: false,
                    event: 0,
                },
            );
            assert_eq!(s.alloc_id_bounded(1), 0);
            assert_eq!(s.alloc_id_bounded(2), 2);
            assert_eq!(s.alloc_id(), 2);
        });
    }

    #[test]
    fn can_unload_now_tracks_activity() {
        // EV-047 (BUG-06): hosting or a live transport socket pins
        // the DLL; idle+closed with no socket may unload. (The
        // refcount-floor true path is not asserted here: parallel
        // lib tests transiently hold references.)
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Hosting));
        assert!(!crate::can_unload_now());
        with_session(|s| s.reset(SessionState::Idle));
        let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        crate::transport::test_set_socket(sock);
        assert!(!crate::can_unload_now());
        crate::transport::stop();
    }

    #[test]
    fn get_caps_sets_ishost_only_when_hosting() {
        // EV-049 (zip intel, shc-p2p-hd BUG-4): DPCAPS_ISHOST must
        // be set while Hosting (incl. after StartSession) and
        // clear otherwise — fill_caps previously always wrote 0.
        let _g = session_test_guard();
        let mut caps = crate::DpCaps {
            dw_size: 0,
            dw_flags: 0,
            dw_max_buffer_size: 0,
            dw_max_queue_size: 0,
            dw_max_players: 0,
            dw_hundred_baud: 0,
            dw_latency: 0,
            dw_max_local_players: 0,
            dw_header_length: 0,
            dw_timeout: 0,
        };
        with_session(|s| s.reset(SessionState::Hosting));
        let hr = unsafe {
            crate::get_caps_impl(std::ptr::null_mut(), &mut caps as *mut crate::DpCaps, 0)
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(
            caps.dw_flags & 0x0000_0002,
            0x0000_0002,
            "DPCAPS_ISHOST while hosting"
        );
        with_session(|s| s.reset(SessionState::Idle));
        let hr = unsafe {
            crate::get_caps_impl(std::ptr::null_mut(), &mut caps as *mut crate::DpCaps, 0)
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(
            caps.dw_flags & 0x0000_0002,
            0,
            "ISHOST clear when not hosting"
        );
    }

    #[test]
    fn get_caps_null_caps_reports_buffertoosmall() {
        // EV-050 corrected: oracle GetCaps(NULL, size_ptr) writes
        // 40 through the size pointer + DPERR_BUFFERTOOSMALL
        // (EV-016/winetest slot14, 32-bit).
        // B-13: a plain flags value (0 or DPGETCAPS_GUARANTEED=1)
        // is NOT a pointer — it must return INVALIDPARAMS instead
        // of writing through address 0/1.
        let hr = unsafe { crate::get_caps_impl(std::ptr::null_mut(), std::ptr::null_mut(), 0) };
        assert_eq!(hr, hresults::DPERR_INVALIDPARAMS.0);
        let hr = unsafe { crate::get_caps_impl(std::ptr::null_mut(), std::ptr::null_mut(), 1) };
        assert_eq!(hr, hresults::DPERR_INVALIDPARAMS.0);
        // Pointer-like flags (the oracle probe) still write 40.
        // (32-bit only: on 64-bit hosts the truncated pointer
        // would not be the stack slot.)
        #[cfg(target_pointer_width = "32")]
        {
            let mut sz: u32 = 0;
            let hr = unsafe {
                crate::get_caps_impl(
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mut sz as *mut u32 as u32,
                )
            };
            assert_eq!(hr, hresults::DPERR_BUFFERTOOSMALL.0);
            assert_eq!(sz, 40);
        }
    }

    #[test]
    fn get_player_address_rejects_unknown_player() {
        // EV-053 (oracle differential TEST-002): Microsoft returns
        // DPERR_INVALIDPLAYER (0x88770096) for nonexistent ids
        // (observed id=0 pre-Open on the self-hosted oracle runner)
        // instead of the catalogue address blob.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Idle));
        let mut size: u32 = 0;
        let hr = unsafe {
            crate::get_player_address_impl(std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut size)
        };
        assert_eq!(hr, hresults::DPERR_INVALIDPLAYER.0);
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let hr = unsafe {
            crate::get_player_address_impl(std::ptr::null_mut(), 1, std::ptr::null_mut(), &mut size)
        };
        assert_eq!(hr, hresults::DPERR_BUFFERTOOSMALL.0);
        assert_eq!(size, 105);
    }

    #[test]
    fn get_player_caps_rejects_unknown_player() {
        // EV-054 (oracle differential TEST-002, run 48984512217):
        // through the IID4A pointer Microsoft returns
        // DPERR_INVALIDPLAYER for nonexistent ids, pre-Open and
        // with a bad dwSize (existence precedes dwSize validation).
        // Supersedes the EV-053 base-pointer 0x88770005 observation.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Idle));
        let mut caps = crate::DpCaps {
            dw_size: 39,
            dw_flags: 0,
            dw_max_buffer_size: 0,
            dw_max_queue_size: 0,
            dw_max_players: 0,
            dw_hundred_baud: 0,
            dw_latency: 0,
            dw_max_local_players: 0,
            dw_header_length: 0,
            dw_timeout: 0,
        };
        let hr = unsafe { crate::get_player_caps_impl(std::ptr::null_mut(), 999, &mut caps, 0) };
        assert_eq!(hr, hresults::DPERR_INVALIDPLAYER.0);
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let hr = unsafe { crate::get_player_caps_impl(std::ptr::null_mut(), 1, &mut caps, 0) };
        assert_eq!(hr, HResult::E_INVALIDARG.0, "bad dwSize for real player");
        caps.dw_size = 40;
        let hr = unsafe { crate::get_player_caps_impl(std::ptr::null_mut(), 1, &mut caps, 0) };
        assert_eq!(hr, HResult::S_OK.0);
    }

    #[test]
    fn every_extern_slot_is_catch_ffi_wrapped() {
        // EV-035 (F5): structural guard for the EV-034 wrapper sweep.
        // A slot-level panic test cannot be triggered through the
        // public ABI (no reachable panic input, and panics in the
        // caller's own extern callback frame are nounwind), so this
        // counts the wrappers in source: removing one anywhere drops
        // a file below its floor and fails here. Floors are the
        // EV-034 counts (session 47, lib 11, lobby 4 = 62 slots).
        let root = env!("CARGO_MANIFEST_DIR");
        for (file, floor) in [
            ("src/session.rs", 47usize),
            ("src/lib.rs", 11usize),
            ("src/lobby.rs", 4usize),
        ] {
            let text = std::fs::read_to_string(format!("{root}/{file}"))
                .unwrap_or_else(|e| panic!("read {file}: {e}"));
            // This test's own source contains the needle once per
            // file entry above... no: the needle literal appears in
            // this test's string, counted only in session.rs (this
            // file), inflating its count by exactly 1. Floors account
            // for that: session floor 47 excludes this occurrence by
            // subtracting it below.
            let mut n = text.matches("catch_ffi(|| unsafe {").count();
            if file == "src/session.rs" {
                n -= 1; // the literal in this test
            }
            assert!(
                n >= floor,
                "{file}: {n} catch_ffi wrappers, expected >= {floor}"
            );
        }
    }

    #[test]
    fn vtable_slot_wrapper_invokes_callback() {
        let _session_guard = session_test_guard();
        // EV-034: every vtable slot is now a catch_ffi wrapper around
        // its *_impl body (REQ-ABI-005). A panic in our own frames is
        // contained by catch_ffi (unit-tested in win32-abi); a panic
        // inside the caller's extern callback frame is nounwind by
        // ABI definition and cannot be contained by any wrapper.
        // Here we verify the wrapper is transparent for normal calls:
        // the callback still runs and S_OK is returned.
        use std::sync::Mutex as StdMutex;
        static SEEN: StdMutex<Vec<u32>> = StdMutex::new(Vec::new());
        unsafe extern "system" fn record(
            id: u32,
            _flags: u32,
            _name: *const DpName,
            _data_size: u32,
            _ctx: *mut c_void,
        ) -> i32 {
            SEEN.lock().unwrap().push(id);
            1 // continue enumeration
        }
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.players.insert(
                55,
                PlayerInfo {
                    name: "Wrap".to_string(),
                    data: Vec::new(),
                    flags: 0,
                    account: Vec::new(),
                    local: false,
                    event: 0,
                },
            );
        });
        let cb = record as *const () as usize as *mut c_void;
        let hr = unsafe {
            enum_players(
                std::ptr::null_mut(),
                std::ptr::null(),
                cb,
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert!(SEEN.lock().unwrap().contains(&55));
        with_session(|s| {
            s.reset(SessionState::Idle);
        });
    }

    #[test]
    fn enum_callback_may_reenter_slots() {
        // EV-037 (REQ-SEC-006): enumeration callbacks run after the
        // session lock is released (snapshot pattern), so a callback
        // may call back into slots on the same object without
        // deadlocking. This pins that contract.
        let _session_guard = session_test_guard();
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        static NESTED_HR: AtomicU32 = AtomicU32::new(u32::MAX);
        static NESTED_RAN: AtomicBool = AtomicBool::new(false);
        unsafe extern "system" fn reenter(
            id: u32,
            _flags: u32,
            _name: *const DpName,
            _data_size: u32,
            _ctx: *mut c_void,
        ) -> i32 {
            let mut buf = [0u8; 64];
            let mut sz: u32 = 64;
            let hr = unsafe {
                get_player_name(
                    std::ptr::null_mut(),
                    id,
                    buf.as_mut_ptr() as *mut c_void,
                    &mut sz,
                )
            };
            NESTED_HR.store(hr, Ordering::SeqCst);
            NESTED_RAN.store(true, Ordering::SeqCst);
            1
        }
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.players.insert(
                66,
                PlayerInfo {
                    name: "Reent".to_string(),
                    data: Vec::new(),
                    flags: 0,
                    account: Vec::new(),
                    local: false,
                    event: 0,
                },
            );
        });
        let cb = reenter as *const () as usize as *mut c_void;
        let hr = unsafe {
            enum_players(
                std::ptr::null_mut(),
                std::ptr::null(),
                cb,
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert!(NESTED_RAN.load(Ordering::SeqCst));
        assert_eq!(NESTED_HR.load(Ordering::SeqCst), HResult::S_OK.0);
        with_session(|s| {
            s.reset(SessionState::Idle);
        });
    }

    #[test]
    fn inbound_guard_and_receive_filters() {
        let _session_guard = session_test_guard();
        // Idle guard (EV-030): remote enqueue dropped outside a session.
        with_session(|s| {
            s.reset(SessionState::Idle);
        });
        enqueue_inbound(2, 1, 0, vec![1, 2, 3]);
        assert_eq!(with_session(|s| s.queue.len()), 0);
        assert_eq!(add_remote_player("Late".to_string()), 0);
        assert!(with_session(|s| s.players.is_empty()));

        // Reference bug 2.7: DPRECEIVE_FROMPLAYER (0x04) filtering and
        // DPRECEIVE_PEEK (0x08) non-consuming fetch.
        with_session(|s| {
            s.reset(SessionState::Hosting);
        });
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        enqueue_inbound(7, 1, 0, vec![1]);
        enqueue_inbound(9, 1, 0, vec![2, 2]);
        let mut buf = [0u8; 4];
        let mut from: u32 = 9;
        let mut to: u32 = 0;
        let mut sz: u32 = 1;
        // Probe for sender 9: reports its size, pops nothing.
        let hr = unsafe {
            receive(
                std::ptr::null_mut(),
                &mut from,
                &mut to,
                0x04,
                buf.as_mut_ptr() as *mut c_void,
                &mut sz,
            )
        };
        assert_eq!(hr, hresults::DPERR_BUFFERTOOSMALL.0);
        assert_eq!((from, sz), (9, 2));
        // Peek fetch for sender 9: copies data, keeps the message.
        sz = 4;
        from = 9;
        let hr = unsafe {
            receive(
                std::ptr::null_mut(),
                &mut from,
                &mut to,
                0x04 | 0x08,
                buf.as_mut_ptr() as *mut c_void,
                &mut sz,
            )
        };
        assert_eq!(hr, 0);
        assert_eq!(&buf[..2], &[2, 2]);
        assert_eq!(with_session(|s| s.queue.len()), 2);
        // Real fetch pops only sender 9's message.
        sz = 4;
        from = 9;
        let hr = unsafe {
            receive(
                std::ptr::null_mut(),
                &mut from,
                &mut to,
                0x04,
                buf.as_mut_ptr() as *mut c_void,
                &mut sz,
            )
        };
        assert_eq!(hr, 0);
        assert_eq!(with_session(|s| s.queue.len()), 1);
        // No more messages from 9.
        sz = 4;
        from = 9;
        let hr = unsafe {
            receive(
                std::ptr::null_mut(),
                &mut from,
                &mut to,
                0x04,
                buf.as_mut_ptr() as *mut c_void,
                &mut sz,
            )
        };
        assert_eq!(hr, hresults::DPERR_NOMESSAGES.0);

        // BUG_REPORT B1: dwMaxPlayers cap (0 = unlimited), B2: destroy
        // scrubs group memberships.
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.max_players = 2;
            for (id, nm) in [(1u32, "A"), (2, "B")] {
                s.players.insert(
                    id,
                    PlayerInfo {
                        name: nm.to_string(),
                        data: Vec::new(),
                        flags: 0,
                        account: Vec::new(),
                        local: false,
                        event: 0,
                    },
                );
            }
            s.groups.insert(
                9,
                GroupInfo {
                    name: "G".to_string(),
                    data: Vec::new(),
                    parent: 0,
                    members: std::collections::BTreeSet::from([1, 2]),
                    owner: 1,
                    flags: 0,
                    connection: Vec::new(),
                },
            );
        });
        let mut nid: u32 = 0;
        let hr = unsafe {
            create_player(
                std::ptr::null_mut(),
                &mut nid,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                0,
            )
        };
        assert_eq!(hr, hresults::DPERR_CANTCREATEPLAYER.0);
        assert_eq!(with_session(|s| s.players.len()), 2);
        with_session(|s| s.max_players = 0);
        let hr2 = unsafe {
            create_player(
                std::ptr::null_mut(),
                &mut nid,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                0,
            )
        };
        assert_eq!(hr2, 0);
        assert!(nid >= 3 && nid != 9);
        let hr3 = unsafe { destroy_player(std::ptr::null_mut(), 2) };
        assert_eq!(hr3, 0);
        assert!(with_session(|s| !s.groups[&9].members.contains(&2)));
        assert!(with_session(|s| s.groups[&9].members.contains(&1)));

        // Hunt 2026-12-12 (EV-033): local Send outside Hosting/Joined
        // queued a message (and returned S_OK) that seeded the next
        // session — the EV-030 inbound guard only covered remote paths.
        with_session(|s| {
            s.reset(SessionState::Idle);
        });
        let mut one = 9u8;
        let hr = unsafe {
            send(
                std::ptr::null_mut(),
                1,
                0,
                0,
                &mut one as *mut u8 as *mut c_void,
                1,
            )
        };
        assert_eq!(hr, hresults::DPERR_UNINITIALIZED.0);
        assert_eq!(with_session(|s| s.queue.len()), 0);

        // EV-036: sibling state guards (same seeding class as the
        // EV-033 Send guard above). CreatePlayer/CreateGroup in Idle
        // created entities that survive into the next Open (Open
        // does not clear players/groups); StartSession in Idle set
        // session_started. All must require Hosting/Joined.
        let mut new_id: u32 = 0;
        let hr = unsafe {
            create_player(
                std::ptr::null_mut(),
                &mut new_id,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                0,
            )
        };
        assert_eq!(hr, hresults::DPERR_UNINITIALIZED.0);
        assert!(with_session(|s| s.players.is_empty()));
        let hr = unsafe {
            create_group(
                std::ptr::null_mut(),
                &mut new_id,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                0,
            )
        };
        assert_eq!(hr, hresults::DPERR_UNINITIALIZED.0);
        assert!(with_session(|s| s.groups.is_empty()));
        let hr = unsafe { start_session(std::ptr::null_mut(), 0, 0) };
        assert_eq!(hr, hresults::DPERR_UNINITIALIZED.0);
        assert!(!with_session(|s| s.session_started));

        with_session(|s| {
            s.reset(SessionState::Hosting);
        });
        assert_eq!(with_session(|s| s.queue.len()), 0);
        // EV-036: roster insertion of id 0 (DPID_ALLPLAYERS sentinel)
        // must never create a player entry.
        insert_player_with_id(0, "Zero".to_string());
        assert!(!with_session(|s| s.players.contains_key(&0)));
        // EV-037 (REQ-SEC-003): oversized Send claim is rejected by
        // the copy_in cap before any read (small buffer, huge claim).
        let q_before = with_session(|s| s.queue.len());
        let hr = unsafe {
            send(
                std::ptr::null_mut(),
                1,
                0,
                0,
                &mut one as *mut u8 as *mut c_void,
                16 * 1024 * 1024 + 1,
            )
        };
        assert_eq!(hr, HResult::E_INVALIDARG.0);
        assert_eq!(with_session(|s| s.queue.len()), q_before);

        // Hunt 2026-12-12: a remote name carrying an interior NUL was
        // stored verbatim, so C-string consumers (EnumPlayers CString,
        // GetPlayerName) saw a truncated/different name.
        let rid = add_remote_player("Bad\0Name".to_string());
        assert_ne!(rid, 0);
        assert_eq!(with_session(|s| s.players[&rid].name.clone()), "Bad");
        rename_player(rid, "New\0X".to_string());
        assert_eq!(with_session(|s| s.players[&rid].name.clone()), "New");
        insert_player_with_id(rid, "Ins\0Y".to_string());
        assert_eq!(with_session(|s| s.players[&rid].name.clone()), "Ins");

        // Hunt 2026-12-12: AddGroupToGroup accepted self-parenting and
        // cycles; DestroyGroup left children pointing at the dead group.
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.players.insert(
                1,
                PlayerInfo {
                    name: "A".to_string(),
                    data: Vec::new(),
                    flags: 0,
                    account: Vec::new(),
                    local: false,
                    event: 0,
                },
            );
            for (gid, parent) in [(10u32, 0u32), (11, 10), (12, 0)] {
                s.groups.insert(
                    gid,
                    GroupInfo {
                        name: format!("G{gid}"),
                        data: Vec::new(),
                        parent,
                        members: std::collections::BTreeSet::new(),
                        owner: 1,
                        flags: 0,
                        connection: Vec::new(),
                    },
                );
            }
        });
        let hr = unsafe { add_group_to_group(std::ptr::null_mut(), 10, 10) };
        assert_eq!(hr, hresults::DPERR_INVALIDGROUP.0);
        assert_eq!(with_session(|s| s.groups[&10].parent), 0);
        // 11 is already a child of 10; making 10 a child of 11 cycles.
        let hr = unsafe { add_group_to_group(std::ptr::null_mut(), 11, 10) };
        assert_eq!(hr, hresults::DPERR_INVALIDGROUP.0);
        assert_eq!(with_session(|s| s.groups[&10].parent), 0);
        // Legitimate reparenting still works.
        let hr = unsafe { add_group_to_group(std::ptr::null_mut(), 10, 12) };
        assert_eq!(hr, 0);
        assert_eq!(with_session(|s| s.groups[&12].parent), 10);
        // Destroying 10 reparents its children to 10's parent (0);
        // no surviving group may point at a destroyed group.
        let hr = unsafe { destroy_group(std::ptr::null_mut(), 10) };
        assert_eq!(hr, 0);
        assert!(!with_session(|s| s.groups.contains_key(&10)));
        assert_eq!(with_session(|s| s.groups[&11].parent), 0);
        assert_eq!(with_session(|s| s.groups[&12].parent), 0);

        // Hunt 2026-12-12 (EV-034): rename_player/remove_player (host
        // NAME_UPDATE / LEAVE paths) had no state guard, unlike the
        // EV-030 enqueue/add_remote guards. A late packet processed
        // after Close + reopen could rename/evict a player belonging
        // to the next session. Drop both outside Hosting/Joined.
        with_session(|s| {
            s.reset(SessionState::Idle);
            s.players.insert(
                77,
                PlayerInfo {
                    name: "Stale".to_string(),
                    data: Vec::new(),
                    flags: 0,
                    account: Vec::new(),
                    local: false,
                    event: 0,
                },
            );
        });
        rename_player(77, "Renamed".to_string());
        assert_eq!(with_session(|s| s.players[&77].name.clone()), "Stale");
        remove_player(77);
        assert!(with_session(|s| s.players.contains_key(&77)));
        with_session(|s| {
            s.state = SessionState::Hosting;
        });
        rename_player(77, "Renamed".to_string());
        assert_eq!(with_session(|s| s.players[&77].name.clone()), "Renamed");
        remove_player(77);
        assert!(!with_session(|s| s.players.contains_key(&77)));

        // EV-035 (F4): Close (reset) clears the inbound queue, so a
        // message queued in session A cannot leak into session B via
        // Open. (The concurrent poll-drain race is the documented
        // residual; the sequential Close/Open path is covered here.)
        with_session(|s| {
            s.reset(SessionState::Hosting);
        });
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        enqueue_inbound(2, 1, 0, vec![9, 9]);
        assert_eq!(with_session(|s| s.queue.len()), 1);
        with_session(|s| {
            s.reset(SessionState::Closed);
        });
        assert_eq!(with_session(|s| s.queue.len()), 0);
        with_session(|s| {
            s.state = SessionState::Hosting;
        });
        assert_eq!(with_session(|s| s.queue.len()), 0);

        with_session(|s| {
            s.reset(SessionState::Idle);
        });
    }

    #[test]
    fn inbound_queue_is_capped() {
        // EV-055 (bug hunt): the inbound queue grew without bound —
        // a peer (or local loop) flooding messages the app never
        // Receives could OOM the endpoint. Cap count + total bytes.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        for _ in 0..(MAX_QUEUE_MSGS + 10) {
            enqueue_inbound(2, 0, 0, vec![1u8]);
        }
        assert_eq!(with_session(|s| s.queue.len()), MAX_QUEUE_MSGS);
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        for _ in 0..40 {
            enqueue_inbound(2, 0, 0, vec![0u8; 2 * 1024 * 1024]);
        }
        let (n, nbytes) = with_session(|s| (s.queue.len(), s.queued_bytes));
        assert!(nbytes <= MAX_QUEUE_BYTES, "queued_bytes {nbytes} over cap");
        assert!(n < 40, "byte cap did not engage (n={n})");
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn local_send_reports_queue_full() {
        // EV-055: local Send into a full queue must fail loudly
        // with DPERR_QUEUEFULL instead of growing memory.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        for _ in 0..MAX_QUEUE_MSGS {
            enqueue_inbound(1, 1, 0, vec![1u8]);
        }
        let mut buf = [7u8; 4];
        let (hr, _id) = send_impl_id(1, 1, 0, buf.as_mut_ptr() as *mut c_void, 4, 0);
        assert_eq!(hr, hresults::DPERR_QUEUEFULL.0);
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn bh2_group_membership_and_parent_ops() {
        // Bug-hunt report item 1 (production unwrap/expect audit):
        // group membership/parent ops and Receive must keep their
        // documented HRESULTs and queue accounting after the
        // invariant-check unwraps are replaced with pattern matching.
        // Valid ids -> S_OK; unknown group -> DPERR_INVALIDGROUP;
        // unknown player -> DPERR_INVALIDPLAYER; wrong-parent
        // delete -> DPERR_INVALIDGROUP with parent unchanged.
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.players.insert(
                1,
                PlayerInfo {
                    name: "Host".to_string(),
                    data: Vec::new(),
                    flags: 0,
                    account: Vec::new(),
                    local: true,
                    event: 0,
                },
            );
            s.players.insert(
                2,
                PlayerInfo {
                    name: "Guest".to_string(),
                    data: Vec::new(),
                    flags: 0,
                    account: Vec::new(),
                    local: false,
                    event: 0,
                },
            );
            for gid in [10u32, 11, 12] {
                s.groups.insert(
                    gid,
                    GroupInfo {
                        name: format!("G{gid}"),
                        data: Vec::new(),
                        parent: 0,
                        members: std::collections::BTreeSet::new(),
                        owner: 1,
                        flags: 0,
                        connection: Vec::new(),
                    },
                );
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let hr = unsafe { add_player_to_group_impl(std::ptr::null_mut(), 10, 2) };
        assert_eq!(hr, HResult::S_OK.0);
        assert!(with_session(|s| s.groups[&10].members.contains(&2)));
        let hr = unsafe { add_player_to_group_impl(std::ptr::null_mut(), 99, 2) };
        assert_eq!(hr, hresults::DPERR_INVALIDGROUP.0);
        let hr = unsafe { add_player_to_group_impl(std::ptr::null_mut(), 10, 99) };
        assert_eq!(hr, hresults::DPERR_INVALIDPLAYER.0);
        let hr = unsafe { delete_player_from_group_impl(std::ptr::null_mut(), 10, 2) };
        assert_eq!(hr, HResult::S_OK.0);
        assert!(!with_session(|s| s.groups[&10].members.contains(&2)));
        let hr = unsafe { delete_player_from_group_impl(std::ptr::null_mut(), 99, 2) };
        assert_eq!(hr, hresults::DPERR_INVALIDGROUP.0);
        let hr = unsafe { delete_player_from_group_impl(std::ptr::null_mut(), 10, 99) };
        assert_eq!(hr, hresults::DPERR_INVALIDPLAYER.0);

        let hr = unsafe { add_group_to_group_impl(std::ptr::null_mut(), 10, 11) };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(with_session(|s| s.groups[&11].parent), 10);
        // Wrong (but existing) parent: error, parent unchanged.
        let hr = unsafe { delete_group_from_group_impl(std::ptr::null_mut(), 12, 11) };
        assert_eq!(hr, hresults::DPERR_INVALIDGROUP.0);
        assert_eq!(with_session(|s| s.groups[&11].parent), 10);
        let hr = unsafe { delete_group_from_group_impl(std::ptr::null_mut(), 99, 11) };
        assert_eq!(hr, hresults::DPERR_INVALIDGROUP.0);
        let hr = unsafe { delete_group_from_group_impl(std::ptr::null_mut(), 10, 11) };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(with_session(|s| s.groups[&11].parent), 0);

        // Receive pops the message and decrements queued_bytes to 0
        // (the queue.remove(pos).expect site).
        enqueue_inbound(2, 1, 0, b"hello".to_vec());
        assert_eq!(with_session(|s| s.queued_bytes), 5);
        let mut from: u32 = 0;
        let mut to: u32 = 0;
        let mut data = [0u8; 8];
        let mut size = data.len() as u32;
        let hr = unsafe {
            receive_impl(
                std::ptr::null_mut(),
                &mut from,
                &mut to,
                0,
                data.as_mut_ptr() as *mut c_void,
                &mut size,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(&data[..5], b"hello");
        let (qlen, qbytes) = with_session(|s| (s.queue.len(), s.queued_bytes));
        assert_eq!((qlen, qbytes), (0, 0));

        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn bh3_remote_name_capped() {
        // Bug hunt 2: sanitize_remote_name truncated at NUL but had
        // no length cap, so a remote peer could store ~65KB names
        // that are then cloned into every roster and sysmsg.
        // Remote names must be capped like local read_cstr (4096).
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.queue.clear();
            s.queued_bytes = 0;
        });
        insert_player_with_id(1, "Host".to_string());
        let id = add_remote_player("x".repeat(10_000));
        assert_ne!(id, 0);
        let stored = with_session(|s| s.players[&id].name.len());
        assert!(
            stored <= 4096,
            "remote name stored uncapped: {stored} bytes"
        );
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn bh3_remote_entity_cap() {
        // Bug hunt 2: with dwMaxPlayers=0 (unlimited) a LAN sender
        // could grow players/groups without bound via JOIN/GroupAdd.
        // Remote entity creation must stop at a generous absolute cap.
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.queue.clear();
            s.queued_bytes = 0;
        });
        insert_player_with_id(1, "Host".to_string());
        for gid in 10000u32..(10000u32 + MAX_REMOTE_ENTITIES as u32 + 10) {
            insert_group_with_id(gid, 0, 1, 0, "G".to_string(), Vec::new(), 0);
        }
        let ngroups = with_session(|s| s.groups.len());
        assert!(
            ngroups <= MAX_REMOTE_ENTITIES,
            "remote groups uncapped: {ngroups}"
        );
        assert_eq!(add_remote_player("Late".to_string()), 0);
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn remote_join_rejected_when_session_disables_new_players_or_joining() {
        let _g = session_test_guard();
        crate::transport::stop();
        for flag in [DPSESSION_NEWPLAYERSDISABLED, DPSESSION_JOINDISABLED] {
            with_session(|s| {
                s.reset(SessionState::Hosting);
                s.flags = flag;
                s.queue.clear();
                s.queued_bytes = 0;
            });
            insert_player_with_id(1, "Host".to_string());
            assert_eq!(add_remote_player("Peer".to_string()), 0);
            assert_eq!(with_session(|s| s.players.len()), 1);
        }
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn bh3_remote_group_parent_cycle_rejected() {
        // Bug hunt 2: local AddGroupToGroup rejects self-parenting
        // and cycles (EV-033), but the remote GroupParent/GroupAdd
        // paths applied any parent, letting a peer create cycles.
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.queue.clear();
            s.queued_bytes = 0;
        });
        insert_player_with_id(1, "Host".to_string());
        insert_group_with_id(10, 0, 1, 0, "A".to_string(), Vec::new(), 0);
        insert_group_with_id(11, 10, 1, 0, "B".to_string(), Vec::new(), 0);
        // 11 is already a child of 10; parenting 10 under 11 cycles.
        apply_remote_group_parent(11, 10, true, 0);
        assert_eq!(with_session(|s| s.groups[&10].parent), 0);
        // Same via a GroupAdd update carrying a cycling parent:
        // other fields still apply, the parent must not.
        insert_group_with_id(10, 11, 1, 0, "A2".to_string(), Vec::new(), 0);
        assert_eq!(with_session(|s| s.groups[&10].parent), 0);
        assert_eq!(with_session(|s| s.groups[&10].name.clone()), "A2");
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn bh3_remote_group_member_requires_existing_player() {
        // Bug hunt 2: remote GroupMember inserted any claimed player
        // id (incl. phantoms and the 0 sentinel); local
        // AddPlayerToGroup requires an existing player.
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.queue.clear();
            s.queued_bytes = 0;
        });
        insert_player_with_id(1, "Host".to_string());
        insert_player_with_id(2, "Peer".to_string());
        // Group owned by peer 2, so the owner check passes and the
        // player-existence guard is what rejects phantom adds.
        insert_group_with_id(10, 0, 2, 0, "A".to_string(), Vec::new(), 0);
        apply_remote_group_member(10, 999, true, 2);
        assert!(!with_session(|s| s.groups[&10].members.contains(&999)));
        apply_remote_group_member(10, 0, true, 2);
        assert!(!with_session(|s| s.groups[&10].members.contains(&0)));
        apply_remote_group_member(10, 1, true, 2);
        assert!(with_session(|s| s.groups[&10].members.contains(&1)));
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn bh3_remote_group_owner_authorization() {
        // Bug hunt 2: a joined peer (sender != 0) may only create
        // and modify groups it owns; the host path (sender 0)
        // stays authoritative. Rejected ops change nothing.
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.queue.clear();
            s.queued_bytes = 0;
        });
        insert_player_with_id(1, "Host".to_string());
        insert_player_with_id(2, "Peer".to_string());
        // Group 10 owned by host (1), group 11 owned by peer (2).
        assert_eq!(
            insert_group_with_id(10, 0, 1, 0, "HostGroup".to_string(), Vec::new(), 0),
            Some(0)
        );
        assert_eq!(
            insert_group_with_id(11, 0, 2, 0, "PeerGroup".to_string(), Vec::new(), 0),
            Some(0)
        );
        // Peer 2 cannot rename the host group; its owner and the
        // authoritative host path can.
        assert!(!apply_remote_group_name(10, "Hacked".to_string(), 2));
        assert_eq!(with_session(|s| s.groups[&10].name.clone()), "HostGroup");
        assert!(apply_remote_group_name(11, "PeerRenamed".to_string(), 2));
        assert!(apply_remote_group_name(10, "HostRenamed".to_string(), 0));
        // Peer cannot create a group claiming another owner, nor
        // overwrite the host group's owner via a GroupAdd update.
        assert_eq!(
            insert_group_with_id(12, 0, 1, 0, "X".to_string(), Vec::new(), 2),
            None
        );
        assert!(!with_session(|s| s.groups.contains_key(&12)));
        assert_eq!(
            insert_group_with_id(12, 0, 2, 0, "X".to_string(), Vec::new(), 2),
            Some(0)
        );
        assert_eq!(
            insert_group_with_id(10, 0, 2, 0, "HostGroup".to_string(), Vec::new(), 2),
            None
        );
        assert_eq!(with_session(|s| s.groups[&10].owner), 1);
        // Peer cannot delete or take over the host group; the
        // owner can transfer it, after which the peer can delete.
        assert!(remove_group_remote(10, 2).is_none());
        assert!(with_session(|s| s.groups.contains_key(&10)));
        assert!(!apply_remote_group_owner(10, 2, 2));
        assert_eq!(with_session(|s| s.groups[&10].owner), 1);
        assert!(apply_remote_group_owner(10, 2, 1));
        assert_eq!(with_session(|s| s.groups[&10].owner), 2);
        assert!(remove_group_remote(10, 2).is_some());
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
    }

    // ---- Bug-hunt report (dplayx-bug-hunt-report.md) red tests ----
    // Written first against the pre-fix code; each asserts the
    // header-correct behaviour the report item demands.

    fn bh_desc(flags: u32, max_players: u32) -> DpSessionDesc2 {
        DpSessionDesc2 {
            dw_size: 80,
            dw_flags: flags,
            guid_instance: Guid::new(0x1111_1111, 0x2222, 0x3333, [1, 2, 3, 4, 5, 6, 7, 8]),
            guid_application: Guid::new(0x4444_4444, 0x5555, 0x6666, [8, 7, 6, 5, 4, 3, 2, 1]),
            dw_max_players: max_players,
            dw_current_players: 0,
            session_name: std::ptr::null_mut(),
            password: std::ptr::null_mut(),
            dw_reserved1: 0,
            dw_reserved2: 0,
            dw_user1: 0,
            dw_user2: 0,
            dw_user3: 0,
            dw_user4: 0,
        }
    }

    #[test]
    fn bh_open_create_stores_desc_flags() {
        // B-04: Open stored the DPOPEN_* method flags (2) as the
        // session dwFlags instead of DPSESSIONDESC2.dwFlags (0x44).
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
        let desc = bh_desc(0x44, 8);
        let hr = unsafe {
            open_impl(
                std::ptr::null_mut(),
                &desc as *const DpSessionDesc2 as *mut c_void,
                0x0000_0002,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(with_session(|s| s.flags), 0x44);
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn bh_initialize_connection_accepts_enum_blob() {
        // B-01: the EnumConnections blob is a DPADDRESS chunk list
        // (first dword = DPAID_TotalSize GUID d1 0x1318f560), which
        // read_blob_size rejected as an over-cap length.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Idle));
        let mut blob = connection_blob(&guids::DPSPGUID_TCPIP);
        let hr = unsafe {
            initialize_connection_impl(std::ptr::null_mut(), blob.as_mut_ptr() as *mut c_void, 0)
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(with_session(|s| s.connection_blob.len()), 80);
    }

    #[test]
    fn bh_cancel_priority_leaves_queue_alone() {
        // B-08: CancelPriority(dwMinPriority, dwMaxPriority, flags)
        // deleted the queued message whose ID equalled dwMinPriority.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        enqueue_inbound(1, 1, 0, b"x".to_vec());
        assert_eq!(with_session(|s| s.queue.len()), 1);
        let hr = unsafe { cancel_priority_impl(std::ptr::null_mut(), 1, 100, 0) };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(with_session(|s| s.queue.len()), 1);
    }

    #[test]
    fn bh_enum_players_reports_player_type() {
        // B-09: EnumPlayers callbacks got dwPlayerType 0 (GROUP).
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEEN_TYPE: AtomicU32 = AtomicU32::new(999);
        unsafe extern "system" fn cap_type(
            _id: u32,
            ty: u32,
            _n: *const DpName,
            _f: u32,
            _c: *mut c_void,
        ) -> i32 {
            SEEN_TYPE.store(ty, Ordering::SeqCst);
            1
        }
        let cb = cap_type as *const () as usize as *mut c_void;
        let hr = unsafe {
            enum_players_impl(
                std::ptr::null_mut(),
                std::ptr::null(),
                cb,
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(SEEN_TYPE.load(Ordering::SeqCst), 1); // DPPLAYERTYPE_PLAYER
    }

    fn seen_rows() -> &'static std::sync::Mutex<Vec<(u32, u32)>> {
        static R: std::sync::OnceLock<std::sync::Mutex<Vec<(u32, u32)>>> =
            std::sync::OnceLock::new();
        R.get_or_init(|| std::sync::Mutex::new(Vec::new()))
    }

    unsafe extern "system" fn record_row(
        id: u32,
        ty: u32,
        _n: *const DpName,
        _f: u32,
        _c: *mut c_void,
    ) -> i32 {
        seen_rows().lock().unwrap().push((id, ty));
        1
    }

    fn insert_test_group(id: u32, member: u32) {
        with_session(|s| {
            let mut members = std::collections::BTreeSet::new();
            members.insert(member);
            s.groups.insert(
                id,
                GroupInfo {
                    name: format!("G{id}"),
                    data: Vec::new(),
                    parent: 0,
                    members,
                    owner: 1,
                    flags: 0,
                    connection: Vec::new(),
                },
            );
        });
    }

    #[test]
    fn enum_players_group_flag_includes_groups() {
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            s.players.get_mut(&1).unwrap().local = true;
            s.queue.clear();
            s.queued_bytes = 0;
        });
        insert_test_group(7, 1);
        let cb = record_row as *const () as usize as *mut c_void;
        let run = |flags: u32| {
            seen_rows().lock().unwrap().clear();
            let hr = unsafe {
                enum_players_impl(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    cb,
                    std::ptr::null_mut(),
                    flags,
                )
            };
            assert_eq!(hr, HResult::S_OK.0);
            seen_rows().lock().unwrap().clone()
        };
        // Without the GROUP bit only the player row appears.
        assert_eq!(run(0), vec![(1, DPPLAYERTYPE_PLAYER)]);
        // With DPENUMPLAYERS_GROUP the group appears as type GROUP.
        assert_eq!(
            run(DPENUMPLAYERS_GROUP),
            vec![(1, DPPLAYERTYPE_PLAYER), (7, DPPLAYERTYPE_GROUP)]
        );
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn enum_groups_local_remote_filter() {
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        insert_player_with_id(2, "Guest".to_string());
        with_session(|s| {
            s.players.get_mut(&1).unwrap().local = true;
            s.queue.clear();
            s.queued_bytes = 0;
        });
        insert_test_group(7, 1); // local member
        insert_test_group(8, 2); // remote member only
        let cb = record_row as *const () as usize as *mut c_void;
        let run_groups = |flags: u32| {
            seen_rows().lock().unwrap().clear();
            let hr = unsafe {
                enum_groups_impl(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    cb,
                    std::ptr::null_mut(),
                    flags,
                )
            };
            assert_eq!(hr, HResult::S_OK.0);
            seen_rows().lock().unwrap().clone()
        };
        assert_eq!(run_groups(0).len(), 2);
        assert_eq!(
            run_groups(DPENUMPLAYERS_LOCAL),
            vec![(7, DPPLAYERTYPE_GROUP)]
        );
        assert_eq!(
            run_groups(DPENUMPLAYERS_REMOTE),
            vec![(8, DPPLAYERTYPE_GROUP)]
        );
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn destroy_player_propagates_leave() {
        let _g = session_test_guard();
        use std::net::UdpSocket;
        use std::time::Duration;
        fn recv_leave_id(l: &UdpSocket, ms: u64) -> Option<u32> {
            l.set_read_timeout(Some(Duration::from_millis(ms))).ok()?;
            let mut buf = [0u8; 64];
            let (n, _) = l.recv_from(&mut buf).ok()?;
            if n >= 9 && &buf[0..4] == b"DPX1" && buf[4] == 6 {
                Some(u32::from_le_bytes(buf[5..9].try_into().unwrap()))
            } else {
                None
            }
        }
        // Joined client: destroying the local player tells the host.
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Joined));
        insert_player_with_id(2, "Guest".to_string());
        with_session(|s| {
            s.players.get_mut(&2).unwrap().local = true;
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        crate::transport::test_set_socket(sender);
        crate::transport::test_set_host_addr(listener.local_addr().unwrap());
        let hr = unsafe { destroy_player(std::ptr::null_mut(), 2) };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(recv_leave_id(&listener, 2000), Some(2));
        // Hosting side: destroying a peer fans LEAVE out to other peers.
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        insert_player_with_id(2, "Guest".to_string());
        insert_player_with_id(3, "Third".to_string());
        with_session(|s| {
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let dead_listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        let peer_listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        crate::transport::test_set_socket(sender);
        crate::transport::test_insert_peer(2, dead_listener.local_addr().unwrap());
        crate::transport::test_insert_peer(3, peer_listener.local_addr().unwrap());
        let hr = unsafe { destroy_player(std::ptr::null_mut(), 2) };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(recv_leave_id(&peer_listener, 2000), Some(2));
        assert_eq!(recv_leave_id(&dead_listener, 300), None);
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn bh_create_player_keeps_lpdata() {
        // B-10: CreatePlayer dropped lpData; GetPlayerData saw size 0.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        let mut id: u32 = 0;
        let data = [9u8, 9, 9, 9];
        let hr = unsafe {
            create_player_impl(
                std::ptr::null_mut(),
                &mut id,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                data.as_ptr() as *mut c_void,
                4,
                0,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        let mut sz: u32 = 4;
        let mut out = [0u8; 4];
        let hr = unsafe {
            get_player_data_impl(
                std::ptr::null_mut(),
                id,
                out.as_mut_ptr() as *mut c_void,
                &mut sz,
                0,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(out, data);
    }

    #[test]
    fn bh_send_to_remote_player_not_echoed_locally() {
        // B-02: a send addressed to a remote player was also queued
        // into the sender's own inbound queue.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        insert_player_with_id(2, "Guest".to_string());
        with_session(|s| {
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let msg = b"secret-to-peer";
        let hr = send_impl(1, 2, 0, msg.as_ptr() as *mut c_void, msg.len() as u32);
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(with_session(|s| s.queue.len()), 0);
    }

    #[test]
    fn bh_get_message_queue_reports_msgs_and_bytes() {
        // B-15: header order is (lpdwNumMsgs, lpdwNumBytes); the code
        // wrote the constant 65535 into NumMsgs and the count
        // into NumBytes.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        enqueue_inbound(1, 1, 0, b"bye".to_vec());
        let mut msgs: u32 = 0;
        let mut bytes: u32 = 0;
        let hr =
            unsafe { get_message_queue_impl(std::ptr::null_mut(), 0, 0, 0, &mut msgs, &mut bytes) };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!((msgs, bytes), (1, 3));
    }

    #[test]
    fn bh_send_validates_from_and_to() {
        // B-18: bogus sender/recipient returned S_OK.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let byte = 1u8;
        let hr = send_impl(99, 1, 0, &byte as *const u8 as *mut c_void, 1);
        assert_eq!(hr, hresults::DPERR_INVALIDPLAYER.0);
        let hr = send_impl(1, 99, 0, &byte as *const u8 as *mut c_void, 1);
        assert_eq!(hr, hresults::DPERR_INVALIDPLAYER.0);
    }

    #[test]
    fn bh_enum_sessions_sends_timedout_callback() {
        // B-11: enumeration never ended with the
        // (NULL, DPESC_TIMEDOUT) callback apps wait for.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        use std::sync::atomic::{AtomicBool, Ordering};
        static TIMEDOUT: AtomicBool = AtomicBool::new(false);
        unsafe extern "system" fn cap_sess(
            desc: *const DpSessionDesc2,
            _to: *mut u32,
            flags: u32,
            _c: *mut c_void,
        ) -> i32 {
            if desc.is_null() && flags & 0x1 != 0 {
                TIMEDOUT.store(true, Ordering::SeqCst);
            }
            1
        }
        let cb = cap_sess as *const () as usize as *mut c_void;
        let hr = unsafe {
            enum_sessions_impl(
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                cb,
                std::ptr::null_mut(),
                0,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert!(TIMEDOUT.load(Ordering::SeqCst));
    }

    #[test]
    fn bh_open_join_unknown_instance_is_nosessions() {
        // B-07/B-16: joining with no matching discovered session
        // returned DPERR_CONNECTIONLOST after a 3 s wait.
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
        let desc = bh_desc(0, 8);
        let hr = unsafe {
            open_impl(
                std::ptr::null_mut(),
                &desc as *const DpSessionDesc2 as *mut c_void,
                0x0000_0001,
            )
        };
        if hr != hresults::DPERR_NOSESSIONS.0 {
            panic!("expected DPERR_NOSESSIONS, got {hr:#010x}");
        }
    }

    #[test]
    fn bh_send_chat_wraps_dpmsg_chat() {
        // B-21: chat arrived as raw text; receivers expect a
        // DPMSG_CHAT (dwType=DPSYS_CHAT 0x0109) wrapping DPCHAT.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            if let Some(p) = s.players.get_mut(&1) {
                p.local = true;
            }
            s.queue.clear();
            s.queued_bytes = 0;
        });
        let text = b"hi chat\0";
        let mut buf = vec![0u8; 32];
        let pbytes = (text.as_ptr() as usize).to_le_bytes();
        buf[8..8 + pbytes.len()].copy_from_slice(&pbytes);
        let need = (8 + core::mem::size_of::<usize>()) as u32;
        buf[0..4].copy_from_slice(&need.to_le_bytes());
        let hr = unsafe {
            send_chat_message_impl(
                std::ptr::null_mut(),
                1,
                1,
                0,
                buf.as_mut_ptr() as *mut c_void,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        let data = with_session(|s| s.queue.front().map(|m| m.data.clone()));
        let data = data.expect("chat queued");
        assert_eq!(&data[0..4], &0x0109u32.to_le_bytes()); // DPSYS_CHAT
        assert!(data.len() >= 36 && &data[36..43] == b"hi chat");
    }

    #[test]
    fn bh_group_connection_settings_deep_copies() {
        // B-20: SetGroupConnectionSettings stored the caller's
        // DPLCONNECTION shallowly — the desc/name/address pointers
        // dangled once the caller freed or reused its buffers.
        let _g = session_test_guard();
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.groups.insert(
                5,
                GroupInfo {
                    name: "G".to_string(),
                    data: Vec::new(),
                    parent: 0,
                    members: std::collections::BTreeSet::new(),
                    owner: 1,
                    flags: 0,
                    connection: Vec::new(),
                },
            );
        });
        let lay = conn_layout();
        let ps = core::mem::size_of::<usize>();
        let mut desc = vec![0u8; 96];
        put_u32(&mut desc, 0, 80);
        let mut sess_name = b"MySession\0".to_vec();
        let mut sess_pass = b"secret\0".to_vec();
        conn_put_ptr(&mut desc, 48, sess_name.as_ptr() as usize);
        conn_put_ptr(&mut desc, 48 + ps, sess_pass.as_ptr() as usize);
        let mut dpname = vec![0u8; lay.dpname_len];
        put_u32(&mut dpname, 0, 16);
        let mut short_n = b"Bob\0".to_vec();
        let mut long_n = b"Bobby\0".to_vec();
        conn_put_ptr(&mut dpname, 8, short_n.as_ptr() as usize);
        conn_put_ptr(&mut dpname, 8 + ps, long_n.as_ptr() as usize);
        let mut addr = b"ADDRBYTES".to_vec();
        let mut conn = vec![0u8; lay.header_len];
        put_u32(&mut conn, 0, lay.header_len as u32);
        conn_put_ptr(&mut conn, lay.desc_field, desc.as_ptr() as usize);
        conn_put_ptr(&mut conn, lay.name_field, dpname.as_ptr() as usize);
        conn[lay.desc_field + ps + ps..lay.desc_field + ps + ps + 4]
            .copy_from_slice(&7u32.to_le_bytes());
        conn_put_ptr(&mut conn, lay.addr_field, addr.as_ptr() as usize);
        put_u32(&mut conn, lay.addr_size_field, addr.len() as u32);
        let hr = unsafe {
            set_group_connection_settings_impl(
                std::ptr::null_mut(),
                0,
                5,
                conn.as_mut_ptr() as *mut c_void,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        // Caller reuses/frees its buffers after Set.
        sess_name.fill(b'X');
        sess_pass.fill(b'X');
        short_n.fill(b'X');
        long_n.fill(b'X');
        addr.fill(b'Y');
        let mut sz: u32 = 0;
        let hr = unsafe {
            get_group_connection_settings_impl(
                std::ptr::null_mut(),
                0,
                5,
                std::ptr::null_mut(),
                &mut sz,
            )
        };
        assert_eq!(hr, hresults::DPERR_BUFFERTOOSMALL.0);
        assert!(sz > 0);
        let mut out = vec![0u8; sz as usize];
        let hr = unsafe {
            get_group_connection_settings_impl(
                std::ptr::null_mut(),
                0,
                5,
                out.as_mut_ptr() as *mut c_void,
                &mut sz,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        let base = out.as_ptr() as usize;
        let desc_p = conn_read_ptr(&out, lay.desc_field);
        assert!((base..base + out.len()).contains(&desc_p));
        let desc_slice = unsafe { std::slice::from_raw_parts(desc_p as *const u8, 80) };
        let nm = conn_read_ptr(desc_slice, 48) as *const u8;
        let pw = conn_read_ptr(desc_slice, 48 + ps) as *const u8;
        assert_eq!(
            unsafe { conn_bounded_cstr(nm) }.as_deref(),
            Some(b"MySession".as_slice())
        );
        assert_eq!(
            unsafe { conn_bounded_cstr(pw) }.as_deref(),
            Some(b"secret".as_slice())
        );
        let dp_p = conn_read_ptr(&out, lay.name_field);
        let dp_slice = unsafe { std::slice::from_raw_parts(dp_p as *const u8, lay.dpname_len) };
        let sh = conn_read_ptr(dp_slice, 8) as *const u8;
        let lo = conn_read_ptr(dp_slice, 8 + ps) as *const u8;
        assert_eq!(
            unsafe { conn_bounded_cstr(sh) }.as_deref(),
            Some(b"Bob".as_slice())
        );
        assert_eq!(
            unsafe { conn_bounded_cstr(lo) }.as_deref(),
            Some(b"Bobby".as_slice())
        );
        let ad_p = conn_read_ptr(&out, lay.addr_field);
        let ad = unsafe { std::slice::from_raw_parts(ad_p as *const u8, 9) };
        assert_eq!(ad, b"ADDRBYTES");
    }

    #[test]
    fn bh_unicode_create_player_and_get_name_roundtrip() {
        // B-06: a Unicode caller creating "Alice" was stored as
        // "A" (UTF-16 buffer read as ANSI) through the ANSI vtable.
        let _g = session_test_guard();
        with_session(|s| s.reset(SessionState::Hosting));
        let mut wide: Vec<u16> = "Alice".encode_utf16().chain(std::iter::once(0)).collect();
        let mut dpname = DpName {
            dw_size: 16,
            dw_flags: 0,
            short_name: wide.as_mut_ptr() as *mut u8,
            long_name: std::ptr::null_mut(),
        };
        let mut id: u32 = 0;
        let hr = unsafe {
            crate::vtable4w::create_player_w(
                std::ptr::null_mut(),
                &mut id,
                &mut dpname,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                0,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(with_session(|s| s.players[&id].name.clone()), "Alice");
        // Wide GetPlayerName writes UTF-16 short+long.
        let mut sz: u32 = 0;
        let hr = unsafe {
            crate::vtable4w::get_player_name_w(
                std::ptr::null_mut(),
                id,
                std::ptr::null_mut(),
                &mut sz,
            )
        };
        assert_eq!(hr, hresults::DPERR_BUFFERTOOSMALL.0);
        let mut buf = vec![0u8; sz as usize];
        let hr = unsafe {
            crate::vtable4w::get_player_name_w(
                std::ptr::null_mut(),
                id,
                buf.as_mut_ptr() as *mut c_void,
                &mut sz,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        let short_p = conn_read_ptr(&buf, 8) as *const u16;
        let mut units = Vec::new();
        for i in 0..16 {
            let u = unsafe { *short_p.add(i) };
            if u == 0 {
                break;
            }
            units.push(u);
        }
        assert_eq!(String::from_utf16_lossy(&units), "Alice");
    }

    #[test]
    fn bh_unicode_open_desc_name() {
        // B-06: session names through Open were truncated the
        // same way ("MySession" -> "M").
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
        let mut wide: Vec<u16> = "MySession"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let desc = DpSessionDesc2 {
            dw_size: 80,
            dw_flags: 0,
            guid_instance: Guid::new(0x1111_1111, 0x2222, 0x3333, [1, 2, 3, 4, 5, 6, 7, 8]),
            guid_application: Guid::new(0x4444_4444, 0x5555, 0x6666, [8, 7, 6, 5, 4, 3, 2, 1]),
            dw_max_players: 8,
            dw_current_players: 0,
            session_name: wide.as_mut_ptr() as *mut u8,
            password: std::ptr::null_mut(),
            dw_reserved1: 0,
            dw_reserved2: 0,
            dw_user1: 0,
            dw_user2: 0,
            dw_user3: 0,
            dw_user4: 0,
        };
        let hr = unsafe {
            crate::vtable4w::open_w(
                std::ptr::null_mut(),
                &desc as *const DpSessionDesc2 as *mut c_void,
                0x0000_0002,
            )
        };
        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(with_session(|s| s.session_name.clone()), "MySession");
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn receive_fromplayer_zero_selects_system_messages() {
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Hosting));
        insert_player_with_id(1, "Host".to_string());
        with_session(|s| {
            s.players.get_mut(&1).unwrap().local = true;
            s.queue.clear();
            s.queued_bytes = 0;
        });

        enqueue_inbound(2, 1, 0, vec![0xAA]);
        queue_sysmsg(vec![0xBB]);

        let mut from = DPID_SYSMSG;
        let mut to = 0;
        let mut data = [0u8; 1];
        let mut size = data.len() as u32;
        let hr = unsafe {
            receive(
                std::ptr::null_mut(),
                &mut from,
                &mut to,
                DPRECEIVE_FROMPLAYER,
                data.as_mut_ptr() as *mut c_void,
                &mut size,
            )
        };

        assert_eq!(hr, HResult::S_OK.0);
        assert_eq!(from, DPID_SYSMSG);
        assert_eq!(data, [0xBB]);
        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
    }

    #[test]
    fn oversized_entity_data_is_rejected_without_state_change() {
        let _g = session_test_guard();
        crate::transport::stop();
        with_session(|s| {
            s.reset(SessionState::Hosting);
            s.players.insert(
                1,
                PlayerInfo {
                    name: "Host".to_string(),
                    data: vec![1],
                    flags: 0,
                    account: Vec::new(),
                    local: true,
                    event: 0,
                },
            );
            s.groups.insert(
                2,
                GroupInfo {
                    name: "Group".to_string(),
                    data: vec![2],
                    parent: 0,
                    members: std::collections::BTreeSet::new(),
                    owner: 1,
                    flags: 0,
                    connection: Vec::new(),
                },
            );
        });
        let sock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        crate::transport::test_set_socket(sock);

        let oversized = vec![0xCC; crate::transport::MAX_ENTITY_DATA + 1];
        let player_hr = unsafe {
            set_player_data(
                std::ptr::null_mut(),
                1,
                oversized.as_ptr() as *mut c_void,
                oversized.len() as u32,
                0,
            )
        };
        let group_hr = unsafe {
            set_group_data(
                std::ptr::null_mut(),
                2,
                oversized.as_ptr() as *mut c_void,
                oversized.len() as u32,
                0,
            )
        };
        assert_eq!(player_hr, hresults::DPERR_SENDTOOBIG.0);
        assert_eq!(group_hr, hresults::DPERR_SENDTOOBIG.0);
        assert_eq!(with_session(|s| s.players[&1].data.clone()), vec![1]);
        assert_eq!(with_session(|s| s.groups[&2].data.clone()), vec![2]);

        let oversized_group = vec![0xDD; crate::transport::MAX_PACKET - 24];
        let mut group_id = 99;
        let create_hr = unsafe {
            create_group(
                std::ptr::null_mut(),
                &mut group_id,
                std::ptr::null_mut(),
                oversized_group.as_ptr() as *mut c_void,
                oversized_group.len() as u32,
                0,
            )
        };
        assert_eq!(create_hr, hresults::DPERR_SENDTOOBIG.0);
        assert_eq!(group_id, 99);
        assert_eq!(with_session(|s| s.groups.len()), 1);
        let nested_create_hr = unsafe {
            create_group_in_group(
                std::ptr::null_mut(),
                2,
                &mut group_id,
                std::ptr::null_mut(),
                oversized_group.as_ptr() as *mut c_void,
                oversized_group.len() as u32,
                0,
            )
        };
        assert_eq!(nested_create_hr, hresults::DPERR_SENDTOOBIG.0);
        assert_eq!(group_id, 99);
        assert_eq!(with_session(|s| s.groups.len()), 1);

        crate::transport::stop();
        with_session(|s| s.reset(SessionState::Idle));
    }
}
