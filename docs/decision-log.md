# Decision Log — DPlayX Rust

Maintained per Blueprint §4.4 (decision log) and §4.3 (change control). Material changes append an entry; nothing is silently overwritten.

## DEC-001 — Blueprint v1.0 approved (G1)

- Date: 2026-12-12
- Decision: Project owner approved docs/DPLAYX-SDLC-001-blueprint-v1.0.md (Document ID DPLAYX-SDLC-001 v1.0) as the governing baseline. Blueprint status line updated from "Proposed baseline; requires project-owner approval" to approved.
- Authority: Project owner (§4.2). Recorded by the acting technical lead.
- Effect: Phase 1 (G1) closes; Phase 2 requirements baselining opens. Approval does not claim RE or implementation completeness (§24).

## DEC-002 — Historical archives are reference evidence only

- Date: 2026-12-12
- Decision: SHC_DirectPlay_Analysis_v2.zip and shc-dplayx-COMPLETE.zip (and their extracted, untracked trees) are reference evidence and independent behavioral references. Their C++ implementations are not copied into the Rust implementation (clean-room, §6.2; no C/C++ implementation layer, §8.1). Findings enter DOC-018 with provenance and classification.
- Authority: Project owner approval (2026-12-12), consistent with Blueprint §0 rule 7.

## DEC-003 — Initial scope phasing defaults (amendable)

- Date: 2026-12-12
- Decision (adopted baseline, changeable by change record): first release core = DP4 + Lobby on the dplayx.dll identity with TCP/IP as first functional provider; DP2/3 per approved Phase 2/4 inventory; DP8 as separate subsystem sequenced after legacy protocol gate G11 (still in project scope, own gate G12); IPX/serial/modem implementation subject to Phase 4 feasibility evidence.
- Roles (§4.1): project owner = repository owner; technical, RE, Rust, protocol, QA, security, and release leads acted explicitly by Hermes Agent until the owner appoints others.
- Open dependencies recorded, not waived: Windows x86 reference environment (Phase 3), Rust toolchain + Windows x86 target (Phase 8), DP8/provider reference binaries (Phase 4/12), GitHub `gh` authentication for CI/branch protection (Phase 8).

## DEC-004 — Rust toolchain installed; §9 workspace scaffolded; MSVC link is the remaining Phase 8 blocker

- Date: 2026-12-12
- Decision/action: Installed rustup with pinned stable 1.100.1 (rust-toolchain.toml: i686-pc-windows-msvc + x86_64-unknown-linux-gnu targets, rustfmt + clippy components). Scaffolded the §9 workspace: root Cargo.toml (resolver 3, edition 2024), 18 crates under crates/, dll/dplayx cdylib crate, tests/* directories, .gitignore, Cargo.lock generated (19 workspace packages, 0 external dependencies yet).
- Verification (executed, exact): `cargo check --workspace` (host) exit 0; `cargo check --workspace --target i686-pc-windows-msvc` exit 0; `cargo fmt --all --check` exit 0; `cargo clippy --workspace --all-targets` exit 0; clean-copy build in scratch dir `cargo check --target i686-pc-windows-msvc` exit 0. `cargo build --target i686-pc-windows-msvc` fails at link: Visual Studio/MSVC linker not present on this Linux host (exit 101, "please ensure Visual Studio 2017 or later...") — cargo-xwin or a Windows build host is required to link dplayx.dll.
- Effect: Phase 8 is partial (toolchain pinned, workspace builds/checks; CI, coding-standard enforcement, branch protection, artifact storage, and MSVC linking outstanding). No requirement in DOC-012 is marked passed by this scaffolding.
- Addendum (same day): installed cargo-xwin 0.24.2; `cargo xwin build -p dplayx --target i686-pc-windows-msvc --xwin-arch x86` exits 0 and links target/i686-pc-windows-msvc/debug/dplayx.dll (100K). Verified independently: `file` reports "PE32 executable (DLL) Intel 80386", REA inspect-artifact reports format=pe architecture=x86, sha256 e92a99c8dc0f54d86a1cd0845296198a4223394f61d85c0b602bff76d44c712f. The DLL is an empty scaffold (no exports yet — Phase 9 work). Default xwin arch set excludes x86 SDK libs; the x86 arch must be requested explicitly or via XWIN_ARCH=x86. Whether release builds standardize on xwin or native MSVC is a Phase 8/16 decision to record in DOC-013.

## DEC-005 — Terminal-only Windows runtime: Wine installed and verified; full Windows VM not feasible on this host

- Date: 2026-12-12
- Host facts (measured): 2 CPUs, 7.8 GiB RAM (~5 GiB available), 7.2 GiB disk free after installs; /dev/kvm present (AMD SVM) but readable only by root (codespace user is not in group kvm); passwordless sudo available; qemu-system-x86 8.2 installable via apt.
- Decision: A full Windows 10/11 VM is not attempted on this host: it needs ≥20 GiB disk for the guest plus a 5–6 GiB ISO (≈11 GiB free before Wine, 7.2 GiB now) and ~4 GiB RAM assignment on a 2-CPU/7.8 GiB container — the install would exhaust the disk and starve the host. This is a resource verdict, not a tooling one; on a larger host the scriptable path is sudo QEMU/KVM with an unattended ISO install.
- Installed instead (terminal-only Windows runtime): Wine 9.0 (wine32+wine64, i386 arch enabled) + Xvfb; working prefix /home/codespace/wp-test (WINEARCH=win64, WoW64 runs 32-bit PEs). Pitfall found: Wine crashes (free(): invalid pointer / segfault) when launched with this shell session's inherited environment; running under a clean environment works reliably: env -i HOME=/home/codespace PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/home/codespace/.cargo/bin WINEPREFIX=/home/codespace/wp-test WINEARCH=win64 xvfb-run -a wine <program>.
- Verification (executed): built winetest.exe (i686-pc-windows-msvc, PE32 console) inside a scratch cargo-xwin project; under Wine it LoadLibraryA-loaded both our scaffold dplayx.dll and the Microsoft oracle reference dplayx.dll by full Z: path (HANDLE=0x7b200000, FREE=1, exit 0 for both).
- Evidence status: Wine is not Microsoft Windows. Results here are development/runtime smoke evidence only and are NOT classified OBSERVED against the original runtime (§6.3). Phase 3's referee environment still requires a real Windows VM; gates G3/G9/G11+ remain blocked on it.

## DEC-006 — Terminal-only execution of the full project; Stable certification explicitly gated on Windows

- Date: 2026-12-12
- Decision: Execute every phase achievable from this terminal (REA static RE, specifications, Rust implementation, cargo-xwin builds, Wine runtime/differential-under-Wine tests labelled non-referee, Linux unit/fuzz/stress tests, packaging, documentation). Target release stage without a Windows referee environment is at most Dev (§15.1): code-complete and Wine/Linux-tested, with DOC-019/DOC-020 publishing exactly which §18.1 criteria remain unverified.
- Explicitly NOT waived: G3 (Windows reference environments), G9/G11/G13/G14/G16 sign-off evidence (COM activation/registration on real Windows, differential interop vs Microsoft runtime on Windows, application interop, clean-machine deployment). No compatibility status above "Unit-tested / Wine-tested" will be claimed for any feature until Windows evidence exists.
- Seeded Phase 4 inventories with REA-generated evidence: evidence/exports/oracle-dplayx-exports.json (11 ordinals, matches verified doc), oracle-dplayx-imports.json, evidence/reference-manifests/ (inspect + sha256sums). See DOC-003.

## DEC-007 — DirectPlay 8 is optional / out of Stable declared scope

- Date: 2026-12-12
- Decision (project owner): DirectPlay 8 is optional. It is excluded from the declared scope for Stable certification; the Stable target is DirectPlay 2/3/4 + Lobby only (the implemented and verified surface).
- Consequences: blueprint §18.1 criterion 7 ("DirectPlay 8 requirements pass for declared scope") is satisfied by this declaration — declared DP8 scope is none. Gate G12 (DP8 Compatibility Baseline) is not applicable. REQ-F-003 and DP8 rows in DOC-012 move to Unsupported/out-of-scope in DOC-019's compatibility matrix (§18.2 status "Unsupported — deliberately not implemented") rather than Not run blockers. The existing DP8 inventory evidence (evidence/interfaces/dp8-inventory.*) is retained as research record; no DP8 implementation is scheduled unless a later decision reverses this.
- Unaffected: all other Stable gates (G3/G9/G11/G13/G14/G16) and §18.1 criteria still require their real-Windows evidence per DEC-006.

## DEC-008 — Dev freeze at v0.0.1-dev; Beta terminology retired; next milestone gated on legacy Windows + a real game

- Date: 2026-12-13
- Decision (project owner): Freeze the current code as the **0.0.1-dev** development milestone (git tag + GitHub release carrying the CI-built DLL). The stage name "Beta" is retired project-wide in favour of "Dev" (version 0.0.1-dev, all crates); historical phase logs under evidence/tests/phase*.txt are dated records and keep their original wording.
- Basis: genuine-Windows CI fully green (tests/build/ordinals/static-CRT/smoke FAILS=0/nettest ping-pong/register-unregister/perf, EV-056 run 49004726291, re-confirmed 49071375102); bug hunts rounds 1–4 closed (EV-056..060, 87 host tests). DOC-012 keeps Draft—partial statuses (formal closure needs G-review, §16.3 preserved).
- Next milestone NOT started until: (a) a legacy Windows environment exists for oracle differential completion + clean-machine COM activation (G3/G9/G11), and (b) at least one real DirectPlay application has been exercised against the DLL (G13). DPX1 v2 work (reliability, fragmentation, lobby subgroup propagation) is designed from that evidence, not before. DEC-006/007 otherwise unchanged.
