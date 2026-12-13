# AI Handover — DPlayX Rust

Snapshot: 2026-12-13, code base `915ce31` (the handover commit sits on
top of it). This file is the starting point for the next AI. It is a
map, not evidence: re-derive live state (Step 1 below) before quoting
any number in it.

## 0. Mission in three lines

Clean-room Rust replacement for Microsoft DirectPlay 2/3/4 + Lobby,
shipping as `dplayx.dll` (PE32 i386). Stage: **Dev 0.0.1-dev**
(code-complete for Dev scope, DEC-006/DEC-008). Next work is mostly
verification and sign-off, not features. DP8 is out of scope (DEC-007).

## 1. Start here (first 10 minutes, in order)

Run these before doing anything else. Expected results are noted so
you can tell deviation from normal.

    git status --short --branch        # on main, clean except untracked
    git log --oneline -5               # HEAD = newest Docs:/EV- commit
    git fetch origin
    git rev-list --left-right --count origin/main...HEAD   # expect: 0 0
    gh run list --limit 5              # latest windows-native: success
    cargo fmt --all --check            # expect: exit 0, no output
    cargo test --workspace             # expect: exit 0, 87 tests pass

Then read, in this order (about 15 minutes):

1. `README.md` — status tables (verify, don't trust; see Pitfalls).
2. `docs/decision-log.md` — DEC-001..008, the why behind everything.
3. `docs/DOC-012-...md` header note (line 9) — what "Draft—partial"
   means and what is still open.
4. `docs/DOC-020-...md` — known limitations, incl. #17-19 divergences.
5. Tail of `docs/DOC-018-...md` — EV-056..EV-063, the newest evidence.
6. `docs/DOC-019-...md` — read last, it is partly stale (Pitfalls).

If you are Hermes: load skill `project-progress-audit` before answering
any "% done / status" question, `rust-windows-cross-build` before
build work. `sdlc-review` is only for the Kanban review lane.

Owner context: the owner is phone-only (Android browser, no desktop /
VS Code). Work terminal-side, send plain tappable URLs in chat, keep
updates short. `gh` is authenticated as OhrElyon26 in this Codespace;
on a fresh Codespace use `gh auth login` device-code flow and let the
owner approve on the phone. Repo: https://github.com/OhrElyon26/dplayx
(local dir may still be named `DPLAYX-SDLC-001`; derive owner/repo
from `git remote -v`, never memory).

## 2. Hard rules (do not violate)

- No C/C++ implementation layer. No game-specific logic in core
  (owner standing rule: universal DirectPlay only; game field reports
  are reference evidence only).
- No compatibility claim above executed evidence. Classes:
  DOCUMENTED / OBSERVED / INFERRED / COMPATIBILITY-DECISION / UNKNOWN.
  Wine results are dev evidence only, never OBSERVED vs Microsoft.
- RTM rows stay `Draft—partial` until owner G-review sign-off recorded
  as a decision. Never self-sign gates, never silently mark complete.
- Do NOT start DPX1 v2 (reliability/fragmentation/auth) until the
  DEC-008 gates exist: (a) legacy-Windows oracle env, (b) real-game
  multiplayer evidence. Design v2 from that evidence.
- Do NOT retry synthetic-mouse Multiplayer entry on hosted CI —
  exhausted in EV-063 (9 runs). It needs a real HID session.
- Do NOT commit game files, installer URLs, or credentials. The
  game-smoke workflow takes them as dispatch-time inputs only.
- Do NOT edit dated logs `evidence/tests/phase*.txt` — historical
  records, keep original wording (even retired terms like "Beta").
- Do NOT promise Windows 7/8: Rust std needs Windows 10+ (EV-048).
- Append-only registers: new evidence = next EV number in DOC-018;
  new decisions = next DEC number in decision-log.md. Never rewrite
  numbered entries.

## 3. Already done (verified, with evidence pointers)

Docs and governance:
- Blueprint v1.0 approved (DEC-001, G1 closed): 18 phases, gates
  G1-G18, 16 acceptance criteria (18.1), stages (15.1).
- DOC-001 charter, DOC-002 SRS (56 REQs), DOC-003 RE spec,
  DOC-004 architecture, DOC-005 design, DOC-006 COM/ABI ICD,
  DOC-012 RTM (56 rows), DOC-016 risks R-001..018,
  DOC-018 evidence EV-001..063 (no gaps), DOC-019 compatibility
  matrix, DOC-020 limitations register, DEC-001..008.
- Static RE vs oracle DLL (REA/Ghidra): catalogues in
  `evidence/interfaces/` (exports/imports, vtable, structures,
  callbacks, lobby, CLSID/IID, DP8 inventory, SHC imports).

Implementation (18 crates + dll/dplayx cdylib, all version 0.0.1-dev):
- 11 oracle exports, ordinals 1-11 exact oracle order
  (`scripts/build/fix-export-ordinals.rs` — MUST run after every link).
- IDirectPlay4A all 53 slots implemented, 0 active stubs
  (DP_VTABLE, crates/com-runtime/src/lib.rs, slots 0-52 real;
  `stubs` module in vtable4a.rs is dead code, 0 call sites).
- Lobby QI family + slot-5 EnumAddress; slots 19+ UNKNOWN arity,
  not exposed, E_NOTIMPL.
- DPX1 UDP transport :47747 — discovery, JOIN (host IDs, session
  password gate), host-relayed MSG — two-process ping/pong passing
  on Wine and real Windows. DPX1 is a Dev decision, NOT oracle-wire.
- FFI guards: `catch_ffi` panic containment, checked builders,
  refcount-aware unload (bug-hunt rounds 1-4, B-01..30, EV-056..060).

Verification executed:
- Host: 87 tests pass; clippy exit 0 (8 warnings, com-runtime);
  fmt clean. (Re-run locally to confirm; numbers as of 2026-12-13.)
- Wine 9.0 smoke suite (dev evidence only, DEC-005).
- Genuine-Windows CI (`windows-latest`,
  .github/workflows/windows-native-test.yml): native tests, MSVC
  build, ordinals, static CRT, smoke FAILS=0 (72 checks),
  nettest ping/pong, register/unregister lifecycle, perf harness.
  Latest run at snapshot: 49118129282 (success on `915ce31`).
- Oracle differential on a borrowed self-hosted Windows PC vs
  Microsoft's DLL (EV-052..054, phase22): 46/68 and 66/68 checks
  reached; divergences documented in DOC-020 #17-19 (QI singleton,
  DPID allocation, caps/address blobs, slot 13/17/18 semantics).
- Perf baselines both DLLs (oracle PC) + ours on windows-latest
  (EV-056; send/recv ~0.61us/op then). Measured, never thresholded.
- Real game (Stronghold Crusader Extreme HD GOG): title + main menu
  reached on genuine Windows with our DLL (EV-061/062); multiplayer
  entry limits documented (EV-063). Screenshot:
  evidence/tests/phase25-game-menu.jpg.
- Registration lifecycle VERIFIED on real Windows CI (EV-038);
  clean-machine COM activation still unproven (runner orphaned HKLM).

Archived binaries (sha256 — verify before trusting):
- evidence/binaries/dplayx.dll (cargo-xwin):
  4cc5a1c1d9e91c877c0141c1902fed77605f26fe011a2fb84d4a5997ff46a1a2
- evidence/binaries/dplayx-windows-native.dll (CI MSVC):
  d53ba500a21ea11a6c156b7d5cfbc7a788995873d64d5e1f1d35337a35943845

## 4. Percentages (always name the denominator; counted 2026-12-13)

- RTM 56 rows: 1 out of scope (REQ-F-003 DP8, DEC-007 — exclude from
  pending, don't count as done). In-scope 55: 12 clean PASS evidence,
  43 partial. Weighted estimate (partial=0.5): ~61% evidence-weighted.
- Formal closure: 0/55. All in-scope rows Draft—partial, even PASS ones.
- Gates 18: 1 closed (G1), 1 N/A (G12), 6 open (G3/G9/G11/G13/G14/G16),
  10 unrecorded (G2/G4/G5/G6/G7/G8/G10/G15/G17/G18). "Unrecorded" is
  not "closed" — never infer sign-off.
- Stable (18.1): not reached, no formal score. Only #7 (DP8 none) and
  #16 (DOC-020 published) visibly met on paper.
- Publication: 0 releases, 0 tags (earlier v0.0.1-dev release removed
  2026-12-13 as not ready). Separate line from code completeness.

## 5. Pending — pick up here (in priority order)

For each item: gate/REQ, blocked on whom, first concrete step.

P1. Doc cleanup — DONE (commit 9c98e55, 2026-12-13; DOC-019/DOC-020
    stale lines updated to EV-052..054/056/061/062, stub comments
    corrected to DP_VTABLE/0-stub-call-sites + lobby EV-051).
    Original item (~30 min, was unblocked):
    DOC-019 lines 31-32, 45, 53-55 still say oracle BLOCKED / no game
    tested / no perf baselines — superseded by EV-052..054/056/061/062.
    DOC-020 #14 (perf "blocked") and partly #12 likewise; stale stub
    comments at com-runtime lib.rs:7 and dll/dplayx lib.rs:8.
    First step: patch those lines to cite the newer EV entries;
    remove or fix the stale comments (stubs module is dead code).
    Verify: grep the stale phrases gone; fmt/test unaffected (docs).
    Commit as `Docs: ...`. Blocked on: nobody.

P2. Legacy-Windows oracle environment (G3/G9/G11; REQ-ABI/COM
    referee rows; REQ-TEST-002 completion). Blocked on: owner
    providing a machine (the borrowed oracle PC was returned,
    EV-055; hosted CI images lack System32 dplayx.dll + SPs).
    First step when available: repeat phase22 method
    (evidence/tests/phase22-oracle-differential.txt) with
    winetest.exe against oracle + ours side-by-side; resolve or
    re-confirm DOC-020 #17-19 divergences; append EV in DOC-018;
    update DOC-019/020 + RTM Result texts (status stays Draft).

P3. Clean-machine COM activation (REQ-OPS-002, REQ-COM-006;
    gates G9/G16). Blocked on: a clean, elevated Windows machine
    (CI runner has orphaned HKLM + non-elevated token, EV-038).
    First step: on that machine, copy the CI DLL, run
    evidence/tests/regtest-main.rs (register/unregister) and
    comtest-main.rs (CoCreateInstance) proving OUR server activates.
    Record EV; update RTM Result for OPS-002.

P4. Real-game multiplayer (G13; REQ-NET-001 app evidence).
    Blocked on: an interactive/HID Windows session (self-hosted
    runner or owner-present session). Hosted synthetic DirectInput
    is exhausted (EV-063) — do not loop on it. Note same-machine
    second game instance is refused by the game's own mutex
    (EV-062), so multiplayer needs two machines or a game+DPX1-peer
    setup. DLL-side multiplayer is already covered by nettest.
    First step: get self-hosted runner registered, then dispatch
    game-smoke with game_mode=multiplayer on it.

P5. Formal G-review / RTM closure (G14 matrix review REQ-NF-007 /
    REQ-NET-002; G17 docs review REQ-DOC-001; then G3/G9/G11/G13/
    G14/G16 sign-offs). Blocked on: owner (project authority).
    First step: prepare the evidence pack (Section 4 numbers + EV
    list + DOC-019/020 after P1), present short to owner on phone,
    record the outcome as a new DEC. AI never self-signs.

P6. DPX1 v2 design (reliability, fragmentation >65,490B currently
    DPERR_SENDTOOBIG, JOIN token/HMAC, lobby subgroup propagation;
    REQ-F-010). Blocked on: P2 + P4 evidence (DEC-008). Do not start
    before. First step then: update evidence/interfaces/
    udp-protocol.md design, DOC-020 items 4/10/11, then implement
    with tests. Until then F-010 stays "unreliable UDP only".

P7. Re-release 0.0.1-dev (tag + GitHub release). Blocked on: owner
    decision (previous release removed as not ready). If owner says
    go: take the windows-native-evidence artifact from the latest
    green CI run, apply+check ordinals, sha256 it, `gh release
    create`, read back with `gh release view`, then update README
    release/run-id lines in the same commit. Never release on AI
    initiative.

P8. Lobby slots 19+ and physical modem/serial providers
    (REQ-NET-001). Blocked on: P2 oracle evidence (arity/semantics
    UNKNOWN in evidence/interfaces/lobby-catalogue.*). REA catalogues
    are the starting point; do not guess arity.

Explicitly NOT pending: DP8 implementation (DEC-007 out of scope;
inventory only in evidence/interfaces/dp8-inventory.*).

## 6. How to execute a task (definition of done)

1. Pick a Pending item; check its "blocked on" — if it's the owner or
   a missing machine, say so in one line and stop, don't improvise.
2. Do the work; verify with executed evidence (tests, CI, harness
   output). Claims without a run don't count (see Hard rules).
3. Record: append next EV number (EV-064+) to DOC-018 with class,
   date, artifact paths; update DOC-019/DOC-020 and RTM Result text
   where evidence changed (status column only via owner DEC, P5).
   If README claims changed (counts, run IDs, ranges), update README
   in the same commit.
4. Local gates: `cargo fmt --all --check`, `cargo test --workspace`,
   `cargo clippy --workspace --all-targets` — all exit 0.
5. Commit + push (Section 7), then verify: ls-remote matches, CI run
   on the new HEAD concludes success. Only then report done, short,
   with the tappable CI/commit links.

## 7. Git conventions (this repo's actual practice)

- Work on `main`, commit directly (no PR flow in history), push to
  `origin/main`. Commit style examples from log:
  `EV-063: multiplayer menu automation limits (...)`,
  `Docs: README refresh to EV-063/DEC-008, no-release status; cargo fmt`,
  `CI game-smoke: ...`.
- Add files explicitly by path; check `git status` before committing
  (never sweep in unrelated untracked files silently — decide each).
- This repo uses SHA-256 object format: GitHub Actions cannot use
  actions/checkout (workflow clones directly instead).
- PUSH HANG WARNING (verified 2026-12-13): in this Codespace a plain
  `git push` hangs indefinitely (the default Codespaces credential
  helper stalls; ls-remote still works, so it looks like a network
  issue — it is not). If a push produces no output for >60s, kill it
  and retry with the gh helper, which pushed instantly:
  `GIT_TERMINAL_PROMPT=0 git -c credential.helper='!gh auth git-credential' push origin main`
- "Make sure and push" means: after push, prove it —
  `git ls-remote origin main` equals local HEAD and
  `gh run list` shows the new-green run. A local commit is not done.
- Never commit secrets, game files, or installer URLs (Hard rules).

## 8. Build and verify recipes

Toolchain: Rust 1.100.1 pinned (rust-toolchain.toml: i686-pc-windows-
msvc + x86_64-unknown-linux-gnu targets, rustfmt, clippy).
Version 0.0.1-dev in all 19 Cargo.toml files (18 crates + dll).

    cargo test --workspace                       # 87 tests, exit 0
    cargo clippy --workspace --all-targets       # exit 0 (8 warnings ok)
    cargo fmt --all --check                      # exit 0

    CARGO_XWIN_ACCEPT_LICENSE=1 cargo xwin build -p dplayx --release \
        --target i686-pc-windows-msvc --xwin-arch x86
    rustc --edition 2024 -O scripts/build/fix-export-ordinals.rs \
        -o fix-export-ordinals
    ./fix-export-ordinals target/i686-pc-windows-msvc/release/dplayx.dll
    ./fix-export-ordinals --check target/i686-pc-windows-msvc/release/dplayx.dll

Ordinal patcher MUST run after every link (DEC-004).
Wine (dev evidence only): crashes under inherited env; use clean env:
env -i HOME=/home/codespace
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/home/codespace/.cargo/bin
WINEPREFIX=/home/codespace/wp-test WINEARCH=win64 xvfb-run -a wine <program>
Real-Windows proof = GitHub Actions windows-native-test.yml
(windows-latest). game-smoke is dispatch-only with URL input.

## 9. Layout map

- dll/dplayx/ — cdylib, 11 exports
- crates/ (18): dplay-types, win32-abi, com-runtime (COM/session/
  lobby/transport — start here for most work), dplay2/3/4,
  dplay8 + protocol-dp8 (inventory only), dplay-lobby,
  address-engine, session-engine, player-engine, group-engine,
  message-engine, protocol-dp4, provider-api, transport, diagnostics
- docs/ — DOC-001..006, DOC-012 RTM, DOC-016 risks, DOC-018 EV
  register, DOC-019 matrix (partly stale), DOC-020 limitations,
  decision-log.md, blueprint
- evidence/ — interfaces/ catalogues + udp-protocol.md, tests/
  (winetest/nettest/regtest/comtest/perf-main.rs + phase*.txt logs),
  binaries/ (archived DLLs), reference-manifests/
- scripts/build/fix-export-ordinals.rs; tests/ per blueprint section 9

## 10. Pitfalls (learned the hard way — don't repeat)

- Memory/snapshots go stale silently: older summaries say Wine-only,
  unpushed, 65-check smoke, "69 checks". Live truth (2026-12-13):
  pushed main, genuine-Windows CI, oracle-PC differential done,
  72-check smoke. Always re-derive: git + `gh run list` + DOC-012/
  DOC-018 + `gh release list`/`git tag`. README claims: test count by
  listing tests, fmt/clippy by exit code, EV/DEC by scanning registers.
- DOC-019 is stale (P1); DOC-020 #14/#12 partly stale. Prefer the
  newest dated EV entry over register prose; flag stale text.
- RTM bucketing: classify by full Result semantics, not PASS
  substring — "PASS ... referee pending" is partial. Reconcile
  buckets to the 56-row total before reporting percentages.
- `stubs` module exists but has 0 call sites — grep before claiming
  stub slots. DP_VTABLE is the shipped truth.
- Release tag != HEAD: `gh release view` + `git rev-list --count
  <tag>..HEAD` before calling any release current. Currently none.
- Builds not byte-reproducible (PE timestamp/PDB GUID): record
  per-build sha256, don't expect identical DLLs across builds.
- CI run IDs in README/this file are snapshots; latest is always
  `gh run list --limit 1`. Update them when they change (Section 6.3).

## Key links

- Repo: https://github.com/OhrElyon26/dplayx
- CI: https://github.com/OhrElyon26/dplayx/actions (latest green run
  at snapshot: 49118129282 on `915ce31`)
- Start docs: README.md, docs/decision-log.md, docs/DOC-012 (RTM),
  docs/DOC-018 (EV-001..063), docs/DOC-020 (limitations)
