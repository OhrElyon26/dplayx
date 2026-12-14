<div align="center">

<img src="assets/icon-256.png" width="128" height="128" alt="DPlayX icon">

# 🎮 DPlayX

### 🦀 Clean-room Rust replacement for Microsoft DirectPlay 2/3/4 + Lobby

[![Rust](https://img.shields.io/badge/Rust-1.100.1-dea584?logo=rust&logoColor=black)](https://www.rust-lang.org)
[![Target](https://img.shields.io/badge/Windows-x86%20%7C%20PE32-0078D6?logo=windows&logoColor=white)](#)
[![Status](https://img.shields.io/badge/Version-0.0.1--dev-blue)](#-status-at-a-glance)
[![Verified](https://img.shields.io/badge/Windows%20CI-Fully%20Green-success)](#-verification)
[![License](https://img.shields.io/badge/License-MIT-blue)](LICENSE)

**Built entirely from the Linux terminal** 🐧➡️🪟 — cross-compiled with `cargo-xwin`, verified under Wine 9.0 **and on genuine Microsoft Windows** (GitHub Actions `windows-latest`, fresh VM per run: native tests, smoke suite, two-process nettest, registration lifecycle).

Approved blueprint: [`docs/DPLAYX-SDLC-001-blueprint-v1.0.md`](docs/DPLAYX-SDLC-001-blueprint-v1.0.md) · Decision **DEC-001**

</div>

---

## 📍 Status at a Glance

| Area | Status |
|---|---|
| 🪟 `dplayx.dll` (PE32 i386) | ✅ Built & verified |
| 🔌 11 oracle exports @ ordinals 1–11 | ✅ Exact oracle order |
| 🎛️ IDirectPlay4A — all 53 slots | ✅ Implemented, **0 stubs** |
| 🛋️ Lobby object | ✅ QI family + `EnumAddress` |
| 🌐 UDP transport "DPX1" | ✅ Two-process ping/pong; session-password JOIN gate |
| 🧪 Real-Windows smoke suite | ✅ **FAILS=0** (72 checks PASS, CI run 49118129282) |
| 🪟 Real-Windows verification | ✅ CI fully green (tests/build/smoke/nettest/registration/perf, EV-056) + oracle differential & perf baselines executed on a self-hosted Windows PC vs Microsoft's DLL (EV-052..054); clean-machine activation still pending |
| 🎮 Real game (Stronghold Crusader Extreme HD) | ⚠️ Main menu reached on genuine Windows (EV-062); Multiplayer-menu entry needs an interactive/HID session — synthetic DirectInput is unreliable in CI (EV-063) |
| 🎱 DirectPlay 8 | ⏳ Out of scope — declared Unsupported (DEC-007), inventoried only |

---

## ✨ What's Implemented

- 🎛️ **Complete DP4A surface** — session/player/group lifecycle, FIFO messaging with `SendEx` message IDs and cancellation, connection settings, chat messages, secure open, QI identity across the DP4 family (separate ANSI IID4A and Unicode IID4 objects/vtables), DPMSG_* system messages, and a working COM class factory. Hosts reject joins when `DPSESSION_NEWPLAYERSDISABLED` or `DPSESSION_JOINDISABLED` is set.
- 🛋️ **Lobby object** — `QueryInterface` for the lobby family plus a real slot-5 `EnumAddress` chunk-walk. (Slots beyond 18 are inventoried with UNKNOWN arity in [`evidence/interfaces/lobby-catalogue.*`](evidence/interfaces/lobby-catalogue.json).)
- 🌐 **Phase 11 UDP transport** — host listener on port **47747**, broadcast discovery, JOIN with host-assigned player IDs and **session-password enforcement**, MSG routing between processes (host-relayed). Wire format documented in [`evidence/interfaces/udp-protocol.md`](evidence/interfaces/udp-protocol.md).
- 🔐 **FFI safety guards** — panic containment at the ABI boundary (`catch_ffi` → `DPERR_EXCEPTION`), null-checked buffer helpers, checked address builders, aggregation rejection, NULL-callback guards, fallible ID allocation, host-aware `DPCAPS_ISHOST`, refcount-aware `DllCanUnloadNow`.
- 🪟 **Clean load on stock Windows** — statically linked CRT (no VC++ redistributable needed); `DllRegisterServer`/`DllUnregisterServer` lifecycle verified on real Windows CI.

### 🔌 DLL Exports (oracle order)

| Ordinal | Export |
|---|---|
| 1 | `DirectPlayCreate` |
| 2 | `DirectPlayEnumerateA` |
| 3 | `DirectPlayEnumerateW` |
| 4 | `DirectPlayLobbyCreateA` |
| 5 | `DirectPlayLobbyCreateW` |
| 6 | `DllCanUnloadNow` |
| 7 | `DllGetClassObject` |
| 8 | `DllRegisterServer` |
| 9 | `DirectPlayEnumerate` |
| 10 | `DllUnregisterServer` |
| 11 | `gdwDPlaySPRefCount` |

---

## 🚀 Build

Requires Rust pinned in [`rust-toolchain.toml`](rust-toolchain.toml) (**1.100.1**) with the `i686-pc-windows-msvc` target and [`cargo-xwin`](https://github.com/rust-cross/cargo-xwin):

```bash
cargo test --workspace
cargo clippy --workspace --all-targets

CARGO_XWIN_ACCEPT_LICENSE=1 cargo xwin build -p dplayx --release \
    --target i686-pc-windows-msvc --xwin-arch x86

rustc --edition 2024 -O scripts/build/fix-export-ordinals.rs -o fix-export-ordinals
./fix-export-ordinals target/i686-pc-windows-msvc/release/dplayx.dll
./fix-export-ordinals --check target/i686-pc-windows-msvc/release/dplayx.dll
```

> ⚠️ The ordinal script **must run after every link** — rustc/lld cannot emit the oracle export order directly (see DEC-004 in the [decision log](docs/decision-log.md)).

Prebuilt DLLs (hash-verified, see below): [`evidence/binaries/dplayx.dll`](evidence/binaries/dplayx.dll) (cargo-xwin build) and [`evidence/binaries/dplayx-windows-native.dll`](evidence/binaries/dplayx-windows-native.dll) (built on real Windows by CI).

---

## 🧪 Verification

All executed on **2026-12-12–13** (Linux Codespace → cargo-xwin → Wine 9.0, plus real-Windows GitHub Actions `windows-latest`):

| Check | Result |
|---|---|
| `cargo test --workspace` | ✅ exit 0 (94 tests) |
| `cargo clippy --workspace --all-targets` | ✅ exit 0 (8 style warnings, all in com-runtime) |
| `cargo fmt --all --check` | ✅ clean |
| Real-Windows smoke (windows-latest CI, run 49118129282) | ✅ **FAILS=0** (72 checks PASS) |
| Two-process networking (discover → join → ping/pong) | ✅ both processes exit 0 (Wine + real Windows CI) |
| Perf harness (real Windows) | ✅ PERF_DONE ok=true — send/recv 0.61µs/op, enum_players 0.32µs/op (EV-056) |
| Real-Windows CI (native tests, MSVC build, ordinals, static CRT, smoke, nettest, registration, perf) | ✅ fully green — latest windows-native run 49118129282, suite recorded in DOC-018 (EV-056) |
| Clean-copy build from tracked files only | ✅ exit 0 |

🔏 Archived evidence-build SHA-256: `dplayx.dll` (cargo-xwin) `4cc5a1c1d9e91c877c0141c1902fed77605f26fe011a2fb84d4a5997ff46a1a2` · `dplayx-windows-native.dll` (CI MSVC, run 48985296305) `d53ba500a21ea11a6c156b7d5cfbc7a788995873d64d5e1f1d35337a35943845` — current-code builds are the `windows-native-evidence` artifact of CI run 49118129282.

🧊 **Dev build:** version `0.0.1-dev` in all crates (DEC-008). No GitHub release is currently published — the earlier `v0.0.1-dev` release and tag were removed on 2026-12-13 (not ready yet). Per DEC-008, the next milestone is gated on a legacy-Windows oracle environment and a real-game test — see decision log.

Full evidence trail: **EV-001 … EV-063** in [`docs/DOC-018-evidence-register.md`](docs/DOC-018-evidence-register.md) · test logs & harnesses in [`evidence/tests/`](evidence/tests/)

---

## 🗂️ Repository Layout

```text
📁 dll/dplayx/          the cdylib exporting the 11 entry points
📁 crates/
   🦀 dplay-types/      GUIDs, HRESULTs, structs, vtable slot map
   🦀 win32-abi/        FFI guards, buffer helpers, registration
   🦀 com-runtime/      COM objects, session engine, lobby, transport
   🦀 (17 more crates)  supporting engines, providers, and protocols
📁 evidence/            catalogues, header provenance, Wine logs+harnesses, binaries/
📁 docs/                DOC-001…020 package, decision log (DEC-001…008), RTM
📁 scripts/build/       ordinal patcher + build helpers
📁 tests/               abi · com · api · protocol · providers · … (per blueprint §9)
```

---

## ⚠️ Honest Limitations

This is a **development build** (version **0.0.1-dev**; terminal-complete per **DEC-006**) — the maximum stage reachable without a legacy Windows oracle environment. Full register: [`docs/DOC-020-known-limitations-register.md`](docs/DOC-020-known-limitations-register.md).

- ⚠️ **Windows 10+ only** — Rust std imports `bcryptprimitives.dll` + `api-ms-win-core-synch` (LoadLibrary fails on Windows 7/8).
- ⚠️ **Oracle differential executed** (EV-052..054): side-by-side runs on a self-hosted Windows PC vs Microsoft's DLL; remaining divergences are documented in DOC-020 items 17–19 (QI identity/refcount model, DPID allocation, provider-form caps/addresses, activation on the oracle machine). Gates G3/G9/G11/G13/G14/G16 remain open pending review.
- ❌ **Clean-machine COM activation unproven** — registration lifecycle is CI-verified on real Windows; activation is blocked on the CI image by an orphaned HKLM registration + non-elevated token.
- ❌ **DPX1 is not Microsoft-wire-compatible** — it's a documented development design decision; the native wire format remains UNKNOWN pending differential capture.
- ❌ **No reliability/fragmentation/auth yet** — transport is unreliable UDP; oversized payloads (>65,490 B) return `DPERR_SENDTOOBIG` instead of fragmenting; no HMAC/token (DPX1 v2 scope).
- ❌ **No DP8 runtime** — out of scope per DEC-007, inventoried from public headers only ([`evidence/interfaces/dp8-inventory.*`](evidence/interfaces/dp8-inventory.json)).
- ⚠️ **Performance measured, thresholds not invented** — ours-vs-Microsoft baselines on the borrowed oracle PC (EV-054) and ours-only on `windows-latest` (EV-056: send/recv 0.61µs/op); no pass/fail thresholds are claimed (§5.3).
- 🧪 **Wine results are development evidence only** — never presented as observations of Microsoft's runtime.

---

## 📚 Documentation

| Doc | Contents |
|---|---|
| [`AI handover`](AI_HANDOVER.md) | Next-AI starting point: live state, denominators, build recipes, pitfalls |
| [`DOC-001`](docs/DOC-001-project-charter.md) | Project charter & decisions |
| [`DOC-002`](docs/DOC-002-software-requirements-specification.md) | Requirements (56 REQ entries) |
| [`DOC-003`](docs/DOC-003-reverse-engineering-specification.md) | RE inventories & oracle evidence |
| [`DOC-004`](docs/DOC-004-system-architecture-document.md) | System architecture |
| [`DOC-005`](docs/DOC-005-detailed-design-specification.md) | Detailed design / FFI contracts |
| [`DOC-006`](docs/DOC-006-com-abi-interface-control-document.md) | COM/ABI interface control |
| [`DOC-012`](docs/DOC-012-requirements-traceability-matrix.md) | Traceability matrix (RTM) |
| [`DOC-016`](docs/DOC-016-risk-register.md) | Risk register (R-001…R-018) |
| [`DOC-018`](docs/DOC-018-evidence-register.md) | Evidence register (EV-001…EV-063) |
| [`DOC-019`](docs/DOC-019-compatibility-matrix.md) | Compatibility matrix (environments, surfaces, §18.2 status) |
| [`DOC-020`](docs/DOC-020-known-limitations-register.md) | Known limitations register |
| [`decision-log`](docs/decision-log.md) | DEC-001…DEC-008 |

🧹 Historical zip archives were **reference evidence only** (DEC-002) — their C++ code was never copied into this Rust implementation. The extracted knowledge lives on as the catalogues under `evidence/`; the archives themselves are not in this repo (git history was collapsed to a single commit on 2026-12-12).

---

<div align="center">

📜 **License:** [MIT](LICENSE) · Copyright © 2026 OhrElyon26

🦀 Written in Rust. No C/C++ implementation layer. Application-independent by design.

</div>
