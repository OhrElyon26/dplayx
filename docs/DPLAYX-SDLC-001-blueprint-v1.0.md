# 🗺️ DPlayX Rust — Complete SDLC Blueprint for AI Handover

*Clean-room reimplementation baseline for Microsoft DirectPlay 2/3/4 + Lobby (DirectPlay 8 as a separate subsystem) — Windows x86 primary, Rust implementation, no C/C++ layer.*

| Field | Value |
|---|---|
| 📄 Document ID | DPLAYX-SDLC-001 |
| 🔖 Version | 1.0 |
| ✅ Status | Approved by project owner 2026-12-12 (see DOC-001 Project Charter, Decision DEC-001) |
| 🦀 Primary language | Rust |
| 🪟 Initial platform | Windows x86 (32-bit) |
| 📦 Primary legacy binary | `dplayx.dll` |
| 🎯 Compatibility target | Documented conformance plus observed behavioral compatibility |

---

## 📑 Table of Contents

- [0. Instructions to the Receiving AI or Engineering Team](#0-instructions-to-the-receiving-ai-or-engineering-team)
- [1. Executive Summary](#1-executive-summary)
- [2. Mission and Objectives](#2-mission-and-objectives)
  - [2.1 Mission](#21-mission)
  - [2.2 Objectives](#22-objectives)
  - [2.3 Quality priorities](#23-quality-priorities)
- [3. Scope](#3-scope)
  - [3.1 In scope](#31-in-scope)
  - [3.2 Out of scope unless separately approved](#32-out-of-scope-unless-separately-approved)
  - [3.3 Binary and runtime scope](#33-binary-and-runtime-scope)
  - [3.4 Compatibility principles](#34-compatibility-principles)
- [4. Governance](#4-governance)
  - [4.1 Roles](#41-roles)
  - [4.2 Decision authority](#42-decision-authority)
  - [4.3 Change control](#43-change-control)
  - [4.4 Project controls](#44-project-controls)
- [5. Requirements Engineering](#5-requirements-engineering)
  - [5.1 Requirement categories](#51-requirement-categories)
  - [5.2 Initial mandatory requirements](#52-initial-mandatory-requirements)
  - [5.3 Performance requirements](#53-performance-requirements)
- [6. Reverse-Engineering Methodology](#6-reverse-engineering-methodology)
  - [6.1 Evidence sources](#61-evidence-sources)
  - [6.2 Clean-room process](#62-clean-room-process)
  - [6.3 Evidence classifications](#63-evidence-classifications)
  - [6.4 Required inventories](#64-required-inventories)
- [7. System Architecture](#7-system-architecture)
  - [7.1 Principles](#71-principles)
  - [7.2 Logical architecture](#72-logical-architecture)
  - [7.3 Component responsibilities](#73-component-responsibilities)
- [8. Rust Engineering Standards](#8-rust-engineering-standards)
  - [8.1 Toolchain and target](#81-toolchain-and-target)
  - [8.2 ABI rules](#82-abi-rules)
  - [8.3 Unsafe Rust](#83-unsafe-rust)
  - [8.4 Concurrency](#84-concurrency)
  - [8.5 Memory management](#85-memory-management)
- [9. Repository Structure](#9-repository-structure)
- [10. The 18 SDLC Phases](#10-the-18-sdlc-phases)
  - [Phase 1 --- Project Initiation and Charter](#phase-1-----project-initiation-and-charter)
  - [Phase 2 --- Requirements Engineering](#phase-2-----requirements-engineering)
  - [Phase 3 --- Reference Environment and Research Setup](#phase-3-----reference-environment-and-research-setup)
  - [Phase 4 --- Reverse Engineering and Behavioral Discovery](#phase-4-----reverse-engineering-and-behavioral-discovery)
  - [Phase 5 --- Evidence and Specification Management](#phase-5-----evidence-and-specification-management)
  - [Phase 6 --- System Architecture and Design](#phase-6-----system-architecture-and-design)
  - [Phase 7 --- Detailed Technical Design](#phase-7-----detailed-technical-design)
  - [Phase 8 --- Development Environment and Engineering Standards](#phase-8-----development-environment-and-engineering-standards)
  - [Phase 9 --- COM and Windows ABI Implementation](#phase-9-----com-and-windows-abi-implementation)
  - [Phase 10 --- DirectPlay API Implementation](#phase-10-----directplay-api-implementation)
  - [Phase 11 --- Protocol and Networking Implementation](#phase-11-----protocol-and-networking-implementation)
  - [Phase 12 --- DirectPlay 8 Implementation](#phase-12-----directplay-8-implementation)
  - [Phase 13 --- Integration and Interoperability](#phase-13-----integration-and-interoperability)
  - [Phase 14 --- Verification and Validation](#phase-14-----verification-and-validation)
  - [Phase 15 --- Hardening and Optimization](#phase-15-----hardening-and-optimization)
  - [Phase 16 --- Release Engineering and Deployment](#phase-16-----release-engineering-and-deployment)
  - [Phase 17 --- Documentation and Operational Readiness](#phase-17-----documentation-and-operational-readiness)
  - [Phase 18 --- Maintenance and Continuous Improvement](#phase-18-----maintenance-and-continuous-improvement)
- [11. Verification and Validation Strategy](#11-verification-and-validation-strategy)
  - [11.1 Test levels](#111-test-levels)
  - [11.2 Differential testing](#112-differential-testing)
  - [11.3 Interoperability matrix](#113-interoperability-matrix)
  - [11.4 Coverage requirements](#114-coverage-requirements)
- [12. Security Engineering](#12-security-engineering)
  - [12.1 Threat model](#121-threat-model)
  - [12.2 Controls](#122-controls)
  - [12.3 Severity](#123-severity)
- [13. Performance Engineering](#13-performance-engineering)
- [14. CI/CD and Build Governance](#14-cicd-and-build-governance)
  - [14.1 Continuous integration](#141-continuous-integration)
  - [14.2 Build reproducibility](#142-build-reproducibility)
  - [14.3 Release pipeline](#143-release-pipeline)
  - [14.4 Dependency governance](#144-dependency-governance)
- [15. Release Management](#15-release-management)
  - [15.1 Release stages](#151-release-stages)
  - [15.2 Versioning](#152-versioning)
  - [15.3 Stable release acceptance](#153-stable-release-acceptance)
- [16. Requirements Traceability](#16-requirements-traceability)
  - [16.1 Model](#161-model)
  - [16.2 Register fields](#162-register-fields)
  - [16.3 Rules](#163-rules)
- [17. Risk Management](#17-risk-management)
  - [17.1 Scoring](#171-scoring)
  - [17.2 Initial risk register](#172-initial-risk-register)
- [18. Acceptance Criteria and Definition of Done](#18-acceptance-criteria-and-definition-of-done)
  - [18.1 Project-level acceptance](#181-project-level-acceptance)
  - [18.2 Compatibility statuses](#182-compatibility-statuses)
  - [18.3 Release blockers](#183-release-blockers)
- [19. Compatibility Matrix](#19-compatibility-matrix)
- [20. Project Milestones](#20-project-milestones)
- [21. Required Project Documents](#21-required-project-documents)
- [22. Definition of Project Success](#22-definition-of-project-success)
- [23. Mandatory Engineering Principles](#23-mandatory-engineering-principles)
- [24. Blueprint Approval Statement](#24-blueprint-approval-statement)

---

# 0. Instructions to the Receiving AI or Engineering Team

This document is the project baseline unless superseded by an approved
revision.

The receiving team must:

1.  Preserve the application-independent scope. Do not introduce
    game-specific names, assumptions, patches, or acceptance criteria.
2.  Treat this document as a plan, not evidence that implementation is
    complete.
3.  Distinguish documented facts, experimentally observed behavior,
    inference, compatibility decisions, and unknowns.
4.  Never claim support merely because code exists or a method returns
    success.
5.  Maintain traceability from requirement to evidence, specification,
    design, implementation, test, and release.
6.  Request missing repositories, reference binaries, environments, or
    decisions instead of inventing them.
7.  Do not designate historical archives as the current source of truth
    without explicit owner approval.
8.  Preserve clean-room research practices and record provenance.
9.  Follow phase order unless an approved dependency or risk justifies
    parallel work.
10. At every phase gate, report deliverables, evidence, unresolved
    issues, risks, test results, and a pass/fail recommendation.

For every substantial task, report: **Objective; Inputs inspected;
Actions performed; Files created or modified; Evidence; Tests and exact
results; Requirements affected; Open questions; Risks; Recommended next
action.**

Never report a test as passed unless it was executed. Distinguish static
inspection from execution, and local peer testing from reference-runtime
interoperability.

------------------------------------------------------------------------

# 1. Executive Summary

DPlayX Rust is a clean-room project to develop a general-purpose
replacement for the legacy Microsoft DirectPlay runtime.

The implementation will be written in Rust and initially target 32-bit
Windows applications.

The primary legacy compatibility target is DirectPlay 2, DirectPlay 3
and DirectPlay 4, including applicable `dplayx.dll` interfaces and
DirectPlay Lobby functionality. DirectPlay 8 is included as a separate
compatibility subsystem with its own API, runtime identity, protocol
implementation and acceptance criteria.

The project has two complementary compatibility objectives:

1.  **Documented conformance:** Implement published DirectPlay
    interfaces, structures, error semantics and protocol specifications
    within the approved scope.
2.  **Observed behavioral compatibility:** Reproduce undocumented
    behavior, implementation quirks, historical compatibility
    requirements and runtime semantics established through controlled
    experiments against original Microsoft implementations.

The project is not limited to one application, game, network topology or
service provider.

Universal compatibility is an engineering objective, not a guarantee.
Claims must be limited to tested combinations and supported features,
and published in an evidence-backed compatibility matrix.

# 2. Mission and Objectives

## 2.1 Mission

Develop a reliable, secure, maintainable and reproducible Rust
implementation of the supported Microsoft DirectPlay runtime interfaces
and associated communication behavior.

## 2.2 Objectives

-   Reconstruct supported DirectPlay COM interfaces.
-   Reproduce relevant Windows DLL loading and activation behavior.
-   Implement DirectPlay 2, 3 and 4 API families.
-   Implement applicable DirectPlay Lobby interfaces.
-   Implement DirectPlay 8 as a separate compatibility subsystem.
-   Reconstruct and implement supported legacy service-provider
    behavior.
-   Implement documented and experimentally established network
    protocols.
-   Support LAN and applicable Internet networking scenarios.
-   Preserve the expected Windows x86 ABI.
-   Establish interoperability with original and independent
    implementations.
-   Maintain requirements, evidence and test traceability.
-   Produce reproducible builds and deployable packages.

## 2.3 Quality priorities

1.  ABI correctness.
2.  COM correctness.
3.  API semantic compatibility.
4.  Protocol correctness.
5.  Interoperability.
6.  Memory safety.
7.  Reliability.
8.  Performance.
9.  Security.
10. Maintainability and reproducibility.

# 3. Scope

## 3.1 In scope

### DirectPlay legacy runtime

-   DirectPlay 2, 3 and 4 interfaces and relevant historical revisions.
-   Session management.
-   Player and group management.
-   Data transmission and reception.
-   Address handling.
-   Session and provider enumeration.
-   Asynchronous operations and event notifications.
-   Error and HRESULT compatibility.

### DirectPlay Lobby

-   Lobby COM interfaces and activation.
-   Application and connection settings.
-   Address enumeration.
-   Application launch integration.
-   Lobby-to-DirectPlay connection behavior.
-   Applicable callbacks and notifications.

### DirectPlay 8

Implement as a separate subsystem. Its scope inventory must cover
applicable documented APIs, including address objects, client, peer,
server and Lobby functionality, service-provider integration, host
enumeration, connection negotiation, messaging, reliability, session
management and applicable voice functionality.

DirectPlay 8 must retain its own API adapters, protocol implementation,
object models and compatibility tests.

### Windows runtime integration

-   x86 Windows DLL generation.
-   Required DLL exports.
-   COM class factories.
-   COM registration and activation.
-   Windows API integration through Rust FFI.
-   Resource and configuration management.
-   Installation, deployment, diagnostics and logging.

### Networking

Investigate and implement applicable TCP/IP, UDP, IPX, serial, modem,
provider-specific discovery and addressing, LAN discovery, Internet
connectivity, reliable and unreliable delivery, NAT traversal where
applicable, and relay functionality where justified by the approved
architecture.

A provider is not implemented merely because an address structure or
enumeration entry exists.

## 3.2 Out of scope unless separately approved

-   Replacement of unrelated Windows networking APIs or system DLLs.
-   Undocumented third-party extensions without evidence or an approved
    requirement.
-   Architectures other than x86 in the initial release.
-   Guaranteed compatibility with every historical application without
    qualification.
-   Interoperability between fundamentally incompatible protocol
    families.

## 3.3 Binary and runtime scope

The primary deliverable is the legacy x86 `dplayx.dll` replacement.

DirectPlay 8 must be mapped to its actual runtime DLL identities,
exports, interfaces and activation behavior through reverse engineering.
The project may produce multiple DLLs and supporting components. Do not
force all DirectPlay generations into one binary for packaging
convenience.

## 3.4 Compatibility principles

-   Published specifications are the baseline.
-   Original Microsoft runtime behavior is the behavioral reference.
-   Independent implementations are secondary interoperability
    references.
-   Undocumented behavior requires recorded evidence.
-   Compatibility exceptions must be explicit and testable.
-   No application-specific workaround may silently become a core
    architectural requirement.

# 4. Governance

## 4.1 Roles

  -----------------------------------------------------------------------
  Role                                Responsibility
  ----------------------------------- -----------------------------------
  Project owner                       Scope, priorities and final
                                      approval

  Technical lead                      Architecture and engineering
                                      decisions

  Reverse-engineering lead            Evidence and behavioral
                                      reconstruction

  Rust implementation lead            Runtime implementation and coding
                                      standards

  Protocol engineering lead           Protocol analysis, codecs and
                                      networking

  QA lead                             Verification, validation and
                                      release acceptance

  Security reviewer                   Threat modelling and security
                                      review

  Release manager                     Build, packaging, deployment and
                                      release control
  -----------------------------------------------------------------------

One person may hold multiple roles, but responsibilities must remain
explicit.

## 4.2 Decision authority

-   Project owner approves scope changes.
-   Technical lead approves architecture changes.
-   Reverse-engineering lead approves evidence classifications.
-   QA lead approves test results and acceptance evidence.
-   Security reviewer approves security exceptions.
-   Release manager approves release packaging.
-   Final release requires project-owner approval.

## 4.3 Change control

Every material change must include a change ID, description, reason,
affected requirements and components, supporting evidence, risk
assessment, test impact, approval, implementation reference and
verification result.

No material compatibility behavior may change without regression
analysis.

## 4.4 Project controls

Maintain a product backlog, requirements register, work breakdown
structure, milestone plan, risk register, decision log, defect register,
evidence register, test execution records and release register.

# 5. Requirements Engineering

Requirements must be uniquely identified and traceable.

## 5.1 Requirement categories

  Prefix      Category
  ----------- ------------------------------
  REQ-F       Functional
  REQ-NF      Non-functional
  REQ-ABI     ABI and binary compatibility
  REQ-COM     COM behavior
  REQ-PROTO   Protocol
  REQ-NET     Networking
  REQ-SEC     Security
  REQ-PERF    Performance
  REQ-OPS     Build and operations
  REQ-DOC     Documentation
  REQ-TEST    Verification and validation

## 5.2 Initial mandatory requirements

### Functional

-   **REQ-F-001:** Implement the approved DirectPlay legacy interface
    inventory.
-   **REQ-F-002:** Implement applicable DirectPlay Lobby interfaces.
-   **REQ-F-003:** Implement the approved DirectPlay 8 interface
    inventory as a separate subsystem.
-   **REQ-F-004:** Support session creation and destruction.
-   **REQ-F-005:** Support session enumeration.
-   **REQ-F-006:** Support connection and joining operations.
-   **REQ-F-007:** Support player creation, enumeration and destruction.
-   **REQ-F-008:** Support groups and membership operations where
    provided by the relevant interface.
-   **REQ-F-009:** Implement supported message transmission and
    reception semantics.
-   **REQ-F-010:** Implement applicable reliable and unreliable delivery
    behavior.
-   **REQ-F-011:** Implement approved address and provider enumeration
    behavior.
-   **REQ-F-012:** Implement applicable asynchronous operations,
    callbacks and event notification.
-   **REQ-F-013:** Reproduce documented and experimentally verified
    error behavior.

### ABI

-   **REQ-ABI-001:** Expose the required x86 Windows DLL interface.
-   **REQ-ABI-002:** Use the verified calling convention and parameter
    layout for every export.
-   **REQ-ABI-003:** Use the correct interface identifier and vtable
    ordering for every COM interface.
-   **REQ-ABI-004:** Verify size, alignment and field offsets for every
    ABI-visible structure.
-   **REQ-ABI-005:** Prevent Rust panics from unwinding across external
    ABI boundaries.
-   **REQ-ABI-006:** Match buffer ownership and memory release
    semantics.

### COM

-   **REQ-COM-001:** Implement required class factory behavior.
-   **REQ-COM-002:** Implement correct `IUnknown` behavior.
-   **REQ-COM-003:** Implement correct `QueryInterface` semantics.
-   **REQ-COM-004:** Implement correct reference counting.
-   **REQ-COM-005:** Implement correct COM object identity behavior.
-   **REQ-COM-006:** Implement approved activation and registration
    behavior.
-   **REQ-COM-007:** Preserve expected callback and object lifetime
    semantics.

### Protocol

-   **REQ-PROTO-001:** Maintain an independent protocol specification
    for each supported protocol family.
-   **REQ-PROTO-002:** Provide test vectors for every implemented packet
    format.
-   **REQ-PROTO-003:** Safely reject malformed and invalid protocol
    input.
-   **REQ-PROTO-004:** Explicitly model session state transitions.
-   **REQ-PROTO-005:** Document version negotiation and compatibility
    behavior.
-   **REQ-PROTO-006:** Verify reliable delivery semantics against
    reference behavior.

### Security

-   **REQ-SEC-001:** Treat network input as untrusted.
-   **REQ-SEC-002:** Validate packet lengths and bounds.
-   **REQ-SEC-003:** Apply explicit limits to externally controlled
    allocations.
-   **REQ-SEC-004:** Use checked arithmetic for network lengths and
    offsets.
-   **REQ-SEC-005:** Fuzz protocol parsers.
-   **REQ-SEC-006:** Prevent unsafe lock reentrancy during callback
    execution.
-   **REQ-SEC-007:** Track and resolve security defects using defined
    severity criteria.

### Non-functional

-   **REQ-NF-001:** Write the implementation in Rust.
-   **REQ-NF-002:** Target Windows x86 for the initial release.
-   **REQ-NF-003:** Support reproducible builds.
-   **REQ-NF-004:** Provide diagnostic logging.
-   **REQ-NF-005:** Separate API adapters, session state, protocol
    codecs and transports.
-   **REQ-NF-006:** Support deterministic automated testing.
-   **REQ-NF-007:** Document compatibility status for every supported
    feature.
-   **REQ-NF-008:** Maintain backward regression tests.

## 5.3 Performance requirements

Establish thresholds through reference measurements before finalizing
them. Measure session creation, discovery, connection establishment,
message throughput and latency, memory and CPU consumption, player and
message-size limits, queue limits, and recovery after connection loss.

Do not adopt arbitrary performance numbers without reference
measurements and workload definitions.

# 6. Reverse-Engineering Methodology

Reverse engineering is a first-class engineering activity.

## 6.1 Evidence sources

-   Microsoft SDK headers and API documentation.
-   Microsoft protocol specifications.
-   Original Windows runtime binaries.
-   PE exports and resource inspection.
-   COM interface inspection.
-   Disassembly.
-   Debugger and API traces.
-   Controlled native test programs.
-   Network packet captures.
-   Independent implementation source used as a behavioral reference.
-   Reproducible application-level experiments.

## 6.2 Clean-room process

Maintain provenance for all reference material. Where legal or licensing
restrictions apply, base implementation on independently produced
specifications and observations rather than copying restricted
implementation code.

Each research activity records researcher, date, reference binary
version, OS version, tool versions, input conditions, observed behavior,
raw evidence location, resulting specification and associated tests.

## 6.3 Evidence classifications

  -----------------------------------------------------------------------
  Classification                      Meaning
  ----------------------------------- -----------------------------------
  DOCUMENTED                          Explicitly specified by an
                                      authoritative specification

  OBSERVED                            Reproduced against an original
                                      runtime

  INFERRED                            Derived from disassembly or
                                      indirect evidence

  COMPATIBILITY-DECISION              Deliberately selected behavior with
                                      rationale

  UNKNOWN                             Insufficient evidence
  -----------------------------------------------------------------------

An undocumented behavior cannot be marked OBSERVED unless its experiment
is repeatable. Independently reproduce observations where practical.
Every material finding links to a requirement, design decision or test.

## 6.4 Required inventories

DLLs, exports, CLSIDs, IIDs, interfaces, vtables, method signatures,
structures, constants, flags, HRESULTs, callbacks, memory ownership,
address formats, service providers, protocol messages, state machines,
and OS/runtime differences.

# 7. System Architecture

## 7.1 Principles

-   Modular design.
-   Explicit ABI boundaries.
-   Separation of API and protocol concerns.
-   Version-specific adapters.
-   Shared internal session engine where semantics permit.
-   Independent protocol implementations.
-   Explicit memory ownership.
-   Deterministic testing.
-   Evidence-backed compatibility decisions.
-   Minimal unsafe Rust.
-   No application-specific core logic.

## 7.2 Logical architecture

``` text
Windows Applications
        |
        v
Windows DLL Compatibility Layer
        |
        v
COM Runtime and Class Factories
        |
        v
API Compatibility Adapters
   |         |          |
   v         v          v
DP2/3/4    Lobby       DP8
   |         |          |
   +---------+----------+
             |
             v
         Core Runtime
             |
   +---------+----------+
   |         |          |
   v         v          v
Session   Messaging   Address
Engine    Engine      Engine
   |         |          |
   +---------+----------+
             |
             v
        Protocol Layer
        |             |
        v             v
     DP4 Codecs    DP8 Codecs
        |             |
        +------+------+
               |
               v
      Provider Abstraction
               |
               v
         Transport Layer
               |
               v
        Windows Networking
```

This is a logical architecture. Final DLL and deployment boundaries must
be established through runtime identity and activation research.

## 7.3 Component responsibilities

-   **Windows ABI layer:** exports, calling conventions, parameter
    validation, structure conversion, HRESULT translation, FFI
    protection, initialization and shutdown.
-   **COM runtime:** class factories, interface negotiation, object
    identity, reference counting, lifetime, registration and activation.
-   **API adapters:** DirectPlay 2, 3, 4, Lobby and DirectPlay 8,
    preserving generation-specific behavior.
-   **Core engine:** sessions, players, groups, descriptions,
    identifiers, events, message queues and lifecycle.
-   **Address engine:** creation, parsing, enumeration, provider data
    and validation.
-   **Protocol engine:** serialization, negotiation, discovery,
    synchronization, delivery, reliability and extensions.
-   **Provider abstraction:** enumeration, capabilities, connection,
    provider-specific addressing and discovery.
-   **Transport layer:** socket lifecycle, send/receive, errors,
    monitoring and cleanup.
-   **Diagnostics:** structured logs, errors, traces, compatibility
    diagnostics and performance measurements.

# 8. Rust Engineering Standards

## 8.1 Toolchain and target

-   Pin the stable Rust toolchain per release.
-   Target Windows x86.
-   Produce native Windows DLLs.
-   Do not use C or C++ as an implementation layer.
-   Windows APIs may be called through Rust FFI.
-   Review and pin external dependencies.

## 8.2 ABI rules

-   Use `#[repr(C)]` for ABI-visible structures.
-   Use the exact verified external calling convention.
-   Use explicit ABI declarations for callbacks.
-   Verify every vtable slot, field offset and structure packing.
-   Never assume Rust default layout matches a Windows structure.
-   Never unwind a panic through an ABI boundary.

## 8.3 Unsafe Rust

Every unsafe block must have a documented safety rationale, pointer
validity assumptions, ownership/lifetime assumptions, minimal scope and
relevant tests. Require additional review where feasible.

## 8.4 Concurrency

Document thread ownership, locking, callback execution, reentrancy,
shutdown synchronization, message queue ownership and cancellation. Do
not invoke callbacks while holding locks that may be reacquired through
reentrant application calls.

## 8.5 Memory management

Define ABI buffer ownership, allocator compatibility, release functions
and bounded allocation policies. Prevent use-after-free, double-free and
stale object references. Verify COM lifetime behavior.

# 9. Repository Structure

Recommended workspace:

``` text
dplayx-rust/
├── Cargo.toml
├── rust-toolchain.toml
├── crates/
│   ├── win32-abi/
│   ├── com-runtime/
│   ├── dplay-types/
│   ├── dplay2/
│   ├── dplay3/
│   ├── dplay4/
│   ├── dplay-lobby/
│   ├── dplay8/
│   ├── address-engine/
│   ├── session-engine/
│   ├── player-engine/
│   ├── group-engine/
│   ├── message-engine/
│   ├── protocol-dp4/
│   ├── protocol-dp8/
│   ├── provider-api/
│   ├── transport/
│   └── diagnostics/
├── dll/
│   ├── dplayx/
│   └── runtime-components/
├── tests/
│   ├── abi/
│   ├── com/
│   ├── api/
│   ├── structures/
│   ├── protocol/
│   ├── providers/
│   ├── interoperability/
│   ├── security/
│   ├── performance/
│   └── applications/
├── evidence/
│   ├── reference-manifests/
│   ├── exports/
│   ├── interfaces/
│   ├── disassembly/
│   ├── traces/
│   ├── packet-captures/
│   └── findings/
├── specifications/
│   ├── requirements/
│   ├── abi/
│   ├── com/
│   └── protocols/
├── docs/
│   ├── architecture/
│   ├── design/
│   ├── decisions/
│   ├── security/
│   ├── testing/
│   ├── releases/
│   └── operations/
└── scripts/
    ├── build/
    ├── test/
    ├── analysis/
    └── packaging/
```

Crate boundaries may evolve, but logical responsibilities must remain
separate.

# 10. The 18 SDLC Phases

Every phase has an objective, activities, deliverables, exit criteria
and formal gate.

## Phase 1 --- Project Initiation and Charter

**Objective:** Establish authorization, scope, ownership and measurable
objectives.

**Activities:** Approve mission and scope; identify stakeholders;
establish governance and decision authority; define constraints and
initial milestones; approve clean-room process.

**Deliverables:** Project Charter; Scope Statement; Stakeholder
Register; Governance Plan; Initial Work Breakdown Structure; Initial
Risk Register; Decision Log.

**Exit criteria:** Mission and scope approved; owners assigned;
governance established; initial risks recorded.

**Gate G1 --- Project Authorization:** Formal project work proceeds
against an approved charter.

## Phase 2 --- Requirements Engineering

**Objective:** Convert the mission into testable functional and
non-functional requirements.

**Activities:** Inventory generations, interfaces and providers; define
functional, ABI, COM, networking, security and performance requirements;
define exclusions and acceptance criteria; establish dependencies.

**Deliverables:** Software Requirements Specification; Functional and
Non-Functional Requirements Registers; Interface Scope Matrix; Provider
Scope Matrix; Initial Requirements Traceability Matrix; Acceptance
Criteria Catalogue.

**Exit criteria:** Every requirement has a unique ID and is testable;
scope boundaries approved; unresolved requirements recorded.

**Gate G2 --- Requirements Baseline:** Components must trace to approved
requirements.

## Phase 3 --- Reference Environment and Research Setup

**Objective:** Establish reproducible reference environments.

**Activities:** Prepare Windows x86 VMs; identify original runtime
versions; record OS builds and installed components; hash binaries;
install analysis tools; prepare native tests, tracing and packet
capture; create clean snapshots.

**Deliverables:** Reference Environment Specification; Setup Scripts;
Reference Binary Manifest; Toolchain Manifest; Test Machine Snapshots;
Research Reproduction Instructions.

**Exit criteria:** Environment reproducible; binaries identified and
hashed; tool versions recorded; tests execute; evidence collection
works.

**Gate G3 --- Research Environment Approval:** Research results must be
reproducible.

## Phase 4 --- Reverse Engineering and Behavioral Discovery

**Objective:** Reconstruct external runtime behavior.

**Activities:** Inspect exports; identify CLSIDs/IIDs; reconstruct
vtables and signatures; identify structure layouts; record callbacks and
memory ownership; capture API sequences and errors; investigate
providers; capture protocol traffic; compare OS versions; investigate
undocumented behavior.

**Deliverables:** Export Inventory; CLSID/IID Registry; COM Interface
Catalogue; Vtable Specification; Structure Catalogue; Calling Convention
Catalogue; HRESULT Catalogue; Callback Catalogue; Memory Ownership
Specification; Protocol and Provider Discovery Reports; Behavioral
Findings Register.

**Exit criteria:** Core inventory established; unknowns recorded;
evidence provenance retained; critical ABI assumptions tested; core
findings reproducible.

**Gate G4 --- Reverse-Engineering Baseline:** No ABI-sensitive
implementation may rely solely on unverified assumptions.

## Phase 5 --- Evidence and Specification Management

**Objective:** Convert findings into controlled engineering
specifications.

**Activities:** Assign evidence IDs and classifications; resolve
conflicting observations; define confidence; create interface, protocol
and provider specifications; link findings to requirements and tests;
establish change control.

**Deliverables:** Reverse Engineering Specification; Evidence Register;
Interface Control Documents; Protocol Specification; Provider
Specification; Behavioral Compatibility Catalogue; Requirements
Traceability Matrix; Specification Decision Log.

**Exit criteria:** Core requirements have supporting specifications;
critical findings have evidence; unknowns have owners; conflicts
documented; specifications version controlled.

**Gate G5 --- Specification Baseline:** Implement against approved
specifications; keep unknowns explicit.

## Phase 6 --- System Architecture and Design

**Objective:** Establish the runtime architecture.

**Activities:** Define DLL boundaries, COM architecture, API adapters,
core engine, session/message/address models, provider/protocol/transport
boundaries, diagnostics, dependencies, threading and ownership.

**Deliverables:** System Architecture Document; Architecture Diagrams;
Component Specifications; Dependency Graph; Data Flow Diagrams; State
Machine Catalogue; Architecture Decision Records; Initial Threat Model.

**Exit criteria:** Major components and dependencies defined; protocol
families separate; API generations independently adaptable; ABI
boundaries clear; decisions reviewed.

**Gate G6 --- Architecture Approval:** Architecture approved before
substantial core development.

## Phase 7 --- Detailed Technical Design

**Objective:** Convert architecture into implementation-ready contracts.

**Activities:** Define Rust types, COM representations and lifetimes,
locking, state machines, serialization, error translation, queue
policies, callbacks, ownership and shutdown semantics.

**Deliverables:** Detailed Design Specification; Internal Interface
Contracts; State Machine Specifications; Data Model; Error Handling
Specification; Memory Ownership Specification; Threading Specification;
Protocol Codec Design; Component Test Design.

**Exit criteria:** Explicit component contracts; ownership and error
paths documented; concurrency specified; tests derivable from design.

**Gate G7 --- Detailed Design Approval:** Critical components require
agreed contracts and test strategies.

## Phase 8 --- Development Environment and Engineering Standards

**Objective:** Establish controlled, repeatable Rust development.

**Activities:** Pin toolchain and x86 target; configure workspace and
dependency policy; establish formatting, linting and unsafe-code
standards; establish review and branch protection; configure automated
builds, tests and artifact storage.

**Deliverables:** Development Environment Specification; Rust Coding
Standard; Dependency Policy; CI Pipeline; Code Review Policy; Unsafe
Code Register; Build Scripts; Developer Onboarding Guide.

**Exit criteria:** Clean checkout builds; x86 architecture verified;
automated tests and static checks execute; dependencies pinned; logs
retained.

**Gate G8 --- Engineering Readiness:** Production implementation follows
approved build and review process.

## Phase 9 --- COM and Windows ABI Implementation

**Objective:** Implement the external Windows binary and COM foundation.

**Activities:** Implement DLL initialization and exports; class
factories and `IUnknown`; interface discovery, reference counting and
identity; registration and activation; HRESULT translation and structure
conversion; FFI panic containment.

**Deliverables:** Rust Windows ABI Layer; COM Runtime; Class Factory
Implementation; Export Manifest; Registration Support; ABI Test Suite;
COM Test Suite; Binary Verification Report.

**Exit criteria:** DLL loads; exports match inventory; declared classes
activate; interface negotiation and reference counting pass; structures
match verified layouts; no panic crosses ABI boundary.

**Gate G9 --- ABI and COM Foundation:** Mandatory blocker gate;
higher-level implementation is unstable while ABI defects remain.

## Phase 10 --- DirectPlay API Implementation

**Objective:** Implement approved DirectPlay 2, 3 and 4 interfaces and
Lobby functionality.

**Activities:** Implement session, player and group operations;
enumeration and addresses; messaging and events; asynchronous behavior
and Lobby; preserve generation-specific semantics and errors.

**Deliverables:** DirectPlay 2 Adapter; DirectPlay 3 Adapter; DirectPlay
4 Adapter; Lobby Subsystem; Session, Player, Group, Address and Message
Engines; API Conformance Results.

**Exit criteria:** Declared interfaces implemented; methods have normal
and error-path tests; callbacks and lifecycle tested; reference
comparisons recorded.

**Gate G10 --- Legacy API Functional Baseline:** Declared core API
functions meet acceptance criteria.

## Phase 11 --- Protocol and Networking Implementation

**Objective:** Implement documented and observed network behavior for
approved protocol families.

**Activities:** Implement codecs and version negotiation; discovery,
connection and session synchronization; player/group updates and message
transport; reliable delivery and provider extensions; disconnect
handling and packet validation.

**Deliverables:** DirectPlay 4 Protocol Engine; Protocol Test Vectors;
Discovery and Connection Implementations; Reliability Implementation;
Network Integration Tests; Protocol Interoperability Report.

**Exit criteria:** Declared messages have test vectors;
serialization/parsing verified; state transitions tested; reference
interoperability demonstrated for declared features; malformed input
rejected safely; disconnect/recovery tested.

**Gate G11 --- Protocol Interoperability:** Local peer communication
alone does not establish compatibility.

## Phase 12 --- DirectPlay 8 Implementation

**Objective:** Implement the separate DirectPlay 8 runtime and protocol
family.

**Activities:** Verify runtime DLL identities; inventory interfaces and
address objects; implement client, peer, server and Lobby functionality;
applicable voice interfaces; host enumeration, negotiation, messaging
and reliability; applicable NAT behavior and provider integration.

**Deliverables:** DirectPlay 8 API Adapter; Object Model; Protocol
Engine; Lobby Implementation; Applicable Voice Components; ABI and
Protocol Test Suites; Runtime Identity and Packaging Specification.

**Exit criteria:** Approved interface inventory implemented; identities
and exports verified; protocol vectors pass; reference interoperability
demonstrated; unsupported features documented.

**Gate G12 --- DirectPlay 8 Compatibility Baseline:** DirectPlay 8
passes independently of DirectPlay 4.

## Phase 13 --- Integration and Interoperability

**Objective:** Validate the integrated runtime and cross-component
behavior.

**Activities:** Integrate COM, API, session, message and transport
layers; integrate Lobby and session creation; test supported protocol
combinations; test multiple local instances and physical machines; test
reference and independent implementations; test
shutdown/reinitialization and application compatibility.

**Deliverables:** Integration Test Plan and Results; Interoperability
Matrix; Application Compatibility Matrix; Defect Register; Integration
Release Candidate.

**Exit criteria:** End-to-end flows pass; cross-component state is
consistent; results reproducible; blocking defects resolved; unsupported
combinations documented.

**Gate G13 --- Integrated Runtime Approval:** End-to-end tests pass
before full-system validation.

## Phase 14 --- Verification and Validation

**Objective:** Establish that implementation satisfies requirements and
compatibility objectives.

**Activities:** Run ABI, COM, functional, structure, protocol, provider,
interoperability, regression, stress, concurrency, memory, security,
performance, application and OS tests.

**Deliverables:** Software Test Plan; Test Case Specification; Test
Execution Records; Requirements Traceability Matrix; Regression Report;
Performance Report; Security Test Report; Compatibility Report;
Verification and Validation Report.

**Exit criteria:** Every release requirement has a result; critical
tests pass; no release blockers remain; regression suite passes;
performance/security criteria met; claims match evidence.

**Gate G14 --- Verification and Validation Approval:** QA approves the
evidence package.

## Phase 15 --- Hardening and Optimization

**Objective:** Prepare the runtime for sustained and potentially
adversarial use.

**Activities:** Fuzz parsers; test malformed API inputs, queue/resource
exhaustion, races, callback reentrancy, connection failure, shutdown,
reinitialization and long-running sessions; optimize measured
bottlenecks; review unsafe Rust and dependency vulnerabilities.

**Deliverables:** Hardening Plan; Fuzz Results; Stress Results; Memory
and Resource Report; Performance Optimization Report; Security Review;
Updated Risk Register.

**Exit criteria:** Critical security defects resolved; no known
memory-safety blocker; resource limits defined; failure recovery tested;
performance targets met; regression suite green.

**Gate G15 --- Release Hardening Approval:** No critical or
high-severity defect remains without an approved exception.

## Phase 16 --- Release Engineering and Deployment

**Objective:** Produce verified and reproducible distribution packages.

**Activities:** Pin release toolchain; clean builds; verify PE
architecture, exports and dependencies; prepare installation,
registration, rollback and uninstallation; generate hashes and notes;
validate clean-machine installation.

**Deliverables:** Release Build; Reproducible Build Record; Package
Manifest; Installation and Registration Instructions; Uninstallation
Script; Rollback Procedure; Release Notes; Artifact Hash Manifest;
Deployment Test Report.

**Exit criteria:** Clean build succeeds; architecture and exports
verified; dependencies documented; install/rollback work; clean-machine
tests pass; artifact integrity protected.

**Gate G16 --- Release Candidate Approval:** Candidate is reproducible,
installable and independently verifiable.

## Phase 17 --- Documentation and Operational Readiness

**Objective:** Ensure the software can be built, installed, diagnosed
and maintained by people other than its original author.

**Activities:** Finalize architecture, API, protocol, developer and
deployment documentation; publish compatibility matrix and known
limitations; publish troubleshooting and security reporting procedures;
review diagnostics.

**Deliverables:** User Documentation; Developer Documentation;
Architecture Documentation; API Documentation; Protocol Documentation;
Installation Guide; Troubleshooting Guide; Compatibility Matrix; Known
Limitations Register; Support and Security Reporting Policy.

**Exit criteria:** Documentation matches binaries; build instructions
independently reproducible; installation validated; limitations
published; maintenance owner assigned.

**Gate G17 --- Operational Readiness:** Project is maintainable without
undocumented knowledge held by one person.

## Phase 18 --- Maintenance and Continuous Improvement

**Objective:** Maintain compatibility, security and reliability after
release.

**Activities:** Monitor and reproduce defects; add regression tests;
review evidence; update protocol findings and dependencies; resolve
security issues; maintain supported runtime versions; publish releases
and deprecations; review risks.

**Deliverables:** Maintenance Plan; Defect and Vulnerability Register;
Compatibility Regression Suite; Release History; Updated Evidence
Register and Specifications; Security Advisories; Maintenance Reports.

**Exit criteria:** Accepted defects have owners; fixes have regression
coverage; claims remain evidence-backed; security issues follow policy;
release history and support status remain current.

**Gate G18 --- Continuous Maintenance Review:** Owner and technical lead
review coverage, risks, defects and maintenance obligations.

# 11. Verification and Validation Strategy

Testing is continuous across all phases.

## 11.1 Test levels

  -----------------------------------------------------------------------
  Test level                          Purpose
  ----------------------------------- -----------------------------------
  Static analysis                     Detect defects before execution

  Unit tests                          Verify individual functions

  ABI tests                           Verify binary compatibility

  COM tests                           Verify object and interface
                                      semantics

  Structure tests                     Verify memory layout

  API conformance                     Verify external API behavior

  Protocol tests                      Verify wire-format behavior

  Provider tests                      Verify provider behavior

  Integration tests                   Verify component interactions

  Interoperability tests              Verify communication with
                                      independent implementations

  System tests                        Verify complete runtime behavior

  Application tests                   Verify real-application
                                      compatibility

  Stress tests                        Verify sustained-load behavior

  Security tests                      Verify resistance to
                                      malformed/hostile input

  Performance tests                   Verify approved thresholds

  Regression tests                    Prevent fixed defects from
                                      returning
  -----------------------------------------------------------------------

## 11.2 Differential testing

Where an original runtime is available, execute equivalent inputs
against the original and Rust runtimes. Capture and compare HRESULTs,
output structures, buffer lengths and contents, callback order and
arguments, object lifetime, state transitions, relevant timing and
network traffic.

Classify differences as expected, documented variation, intentional
compatibility decision, harmless difference, unresolved incompatibility
or release blocker.

## 11.3 Interoperability matrix

  Local implementation   Remote implementation        Objective
  ---------------------- ---------------------------- --------------------------------------
  Rust                   Rust                         Internal consistency
  Rust                   Microsoft                    Compatibility with reference runtime
  Microsoft              Rust                         Reverse interoperability
  Rust                   Independent implementation   Independent validation

Rust-to-Rust testing alone cannot establish interoperability.

## 11.4 Coverage requirements

-   Every ABI-visible function has signature verification.
-   Every COM interface has interface tests.
-   Every public method has normal and error-path tests.
-   Every protocol message has serialization and parsing tests.
-   Every supported state transition has a test.
-   Every security-sensitive parser has fuzz coverage.
-   Every fixed defect has a regression test.
-   Every release feature has an acceptance result.

Coverage percentages are secondary indicators and do not replace
behavioral and interface coverage.

# 12. Security Engineering

## 12.1 Threat model

Assume network peers and application-supplied inputs may be malformed or
hostile.

Threats include malformed packets, invalid lengths, integer overflow,
oversized allocations, resource exhaustion, invalid identifiers,
unexpected state transitions, replay or duplicate messages, callback
reentrancy, races, use-after-free, double-free, DLL search-path risks,
dependency compromise and unsafe FFI behavior.

## 12.2 Controls

-   Validate externally supplied lengths.
-   Bound allocations.
-   Use checked arithmetic.
-   Reject invalid state transitions.
-   Use explicit ownership.
-   Minimize unsafe code.
-   Fuzz protocol parsers.
-   Test concurrency.
-   Audit dependencies.
-   Protect release artifacts.
-   Avoid sensitive data in logs.
-   Maintain vulnerability response procedures.

## 12.3 Severity

  Severity   Response
  ---------- --------------------------------------------------------
  Critical   Release blocker; immediate containment and remediation
  High       Release blocker unless explicitly risk-accepted
  Medium     Prioritized remediation with owner
  Low        Tracked through normal maintenance

Security exceptions must identify risk, affected features, mitigation,
owner and approval.

# 13. Performance Engineering

Measure DLL initialization, COM activation, session creation, discovery,
connection establishment, message latency and throughput, CPU, memory,
queue occupancy, cleanup and disconnect recovery.

Process:

1.  Establish baseline measurements.
2.  Define representative workloads.
3.  Measure original runtime where possible.
4.  Measure Rust implementation.
5.  Identify bottlenecks.
6.  Optimize measured problems.
7.  Repeat regression tests.
8.  Record results.

Quantitative thresholds must be established during requirements and
reference characterization. Publish no performance claim without
measurements and test conditions.

# 14. CI/CD and Build Governance

## 14.1 Continuous integration

Every proposed change should trigger formatting, compilation, static
analysis, unit tests, applicable ABI and structure tests, protocol
tests, dependency checks, unsafe-code review checks and artifact
architecture verification.

## 14.2 Build reproducibility

Each release records source revision, Rust toolchain, target triple,
dependency lockfile, build flags, build environment, build scripts and
artifact hashes.

## 14.3 Release pipeline

``` text
Source Change
     |
     v
Code Review
     |
     v
Static Analysis
     |
     v
Automated Tests
     |
     v
Integration Tests
     |
     v
Security and Regression Tests
     |
     v
Clean Release Build
     |
     v
Binary Verification
     |
     v
Packaging
     |
     v
Release Approval
     |
     v
Publication
```

## 14.4 Dependency governance

Dependencies must be justified and pinned. Monitor advisories, review
unmaintained dependencies, remove unnecessary dependencies and require
regression testing for updates.

# 15. Release Management

## 15.1 Release stages

  Stage                Meaning
  -------------------- -------------------------------------------------------
  Research prototype   Experimental; no compatibility claims
  Alpha                Core architecture and functionality under development
  Dev                  Integrated implementation undergoing broad testing
  Release candidate    Acceptance criteria met, pending final approval
  Stable               Approved release with documented support scope
  Maintenance          Defect and security updates
  Deprecated           No new feature development
  End of life          No further maintenance

## 15.2 Versioning

Use semantic versioning for the project package, supplemented by
explicit runtime compatibility identifiers.

Every release states supported API generations, interfaces, providers,
transports, OS environments, known limitations, test status,
installation requirements and breaking changes.

## 15.3 Stable release acceptance

Requires approved requirements and architecture, passing
ABI/COM/API/protocol/interoperability tests, passing security and
regression gates, verified artifacts, validated deployment, complete
documentation and approved limitations.

# 16. Requirements Traceability

Traceability is mandatory.

## 16.1 Model

``` text
Project Objective
       |
       v
Requirement
       |
       v
Evidence / Specification
       |
       v
Architecture Component
       |
       v
Detailed Design
       |
       v
Implementation
       |
       v
Test Case
       |
       v
Test Result
       |
       v
Release Feature
```

## 16.2 Register fields

  Field              Description
  ------------------ --------------------------------
  Requirement ID     Unique requirement
  Requirement text   Approved requirement
  Evidence ID        Supporting evidence
  Specification ID   Relevant specification
  Component ID       Implementing component
  Design ID          Detailed design reference
  Code reference     Source implementation
  Test ID            Verification test
  Test result        Pass, fail, blocked or not run
  Release            Release containing feature
  Status             Current lifecycle state

## 16.3 Rules

-   No untracked functional requirement.
-   No undocumented compatibility exception.
-   No implementation-only feature without rationale.
-   No release feature without acceptance evidence.
-   No unresolved requirement may be silently marked complete.
-   Defects reference affected requirements and tests where known.

# 17. Risk Management

## 17.1 Scoring

Risk score = Probability × Impact. Use a 1--5 scale for each dimension.

  Score    Classification
  -------- ----------------
  1--4     Low
  5--9     Moderate
  10--16   High
  17--25   Critical

Scores prioritize review; they do not replace engineering judgment.

## 17.2 Initial risk register

  ---------------------------------------------------------------------------
  ID                Risk               Impact            Mitigation
  ----------------- ------------------ ----------------- --------------------
  R-001             Incomplete         High              Controlled
                    knowledge of                         experiments and
                    undocumented                         evidence tracking
                    behavior                             

  R-002             Incorrect x86 COM  Critical          Independent ABI
                    ABI                                  verification and
                                                         native tests

  R-003             Incorrect          Critical          Inventory and
                    interface/vtable                     regression tests
                    mapping                              

  R-004             Protocol           Critical          Packet capture,
                    assumptions prove                    differential tests
                    incorrect                            and vectors

  R-005             Provider behavior  High              Multiple reference
                    differs across                       environments
                    Windows versions                     

  R-006             DirectPlay 8 scope High              Separate
                    underestimated                       interface/protocol
                                                         inventory

  R-007             Legacy transport   High              Provider-specific
                    unavailable in                       feasibility
                    modern                               assessment
                    environments                         

  R-008             Reference behavior High              Repeated experiments
                    cannot be                            and confidence
                    reproduced                           classification

  R-009             Memory ownership   Critical          Explicit allocator
                    mismatch                             and lifetime
                                                         specifications

  R-010             Callback           High              Locking rules and
                    reentrancy causes                    concurrency tests
                    deadlocks                            

  R-011             Queue exhaustion   High              Defined limits,
                    causes message                       error behavior and
                    loss                                 stress tests

  R-012             Dependency         High              Dependency audit and
                    vulnerabilities                      update process

  R-013             Incomplete         High              Broad test corpus
                    application                          and published matrix
                    compatibility                        

  R-014             Build environment  High              Pinned toolchain and
                    cannot be                            clean-build
                    reproduced                           validation

  R-015             Scope expansion    High              Phase gates and
                    delays release                       change control

  R-016             DLL deployment     High              Activation,
                    conflicts with                       search-path and
                    Windows                              clean-machine tests

  R-017             Security defect in Critical          Fuzzing, bounds
                    packet parsing                       validation and
                                                         review

  R-018             DirectPlay         High              Separate
                    generations                          version-specific
                    incorrectly                          adapters and
                    unified                              protocol engines
  ---------------------------------------------------------------------------

Review risks at every phase gate, before release candidates, after
critical defects or major architecture changes, and when new evidence
changes assumptions.

# 18. Acceptance Criteria and Definition of Done

## 18.1 Project-level acceptance

The declared scope is complete only when:

1.  Approved interface inventory is implemented.
2.  DLL identities and exports are verified.
3.  ABI behavior is verified.
4.  COM behavior is verified.
5.  DirectPlay 2/3/4 requirements pass.
6.  Lobby requirements pass.
7.  DirectPlay 8 requirements pass for declared scope.
8.  Declared providers are functional.
9.  Declared protocol features pass test vectors.
10. Reference interoperability is demonstrated.
11. Security acceptance criteria pass.
12. Performance acceptance criteria pass.
13. Deployment is validated.
14. Documentation is complete.
15. Requirements traceability is complete.
16. Known limitations are published.

## 18.2 Compatibility statuses

  -----------------------------------------------------------------------
  Status                              Meaning
  ----------------------------------- -----------------------------------
  Implemented                         Code exists

  Unit-tested                         Component tests pass

  Reference-tested                    Compared against original behavior

  Interoperability-tested             Communicates with an independent
                                      implementation

  Application-tested                  Verified in a real application

  Fully verified                      All applicable acceptance criteria
                                      pass

  Unsupported                         Deliberately not implemented

  Unknown                             Insufficient evidence
  -----------------------------------------------------------------------

A feature is not fully compatible merely because its method returns
success.

## 18.3 Release blockers

No stable release with critical ABI or COM failures, release-blocking
protocol defects, unresolved critical security vulnerabilities,
unverified binary architecture, unreproducible build, missing
install/rollback procedures, missing known limitations or missing test
evidence.

# 19. Compatibility Matrix

Maintain a living matrix:

  Dimension              Required record
  ---------------------- --------------------------------
  Windows version        Exact OS build
  Process architecture   x86
  Runtime generation     DirectPlay 2/3/4/8
  Interface              Exact IID and version
  Method                 Exact method
  Provider               Exact provider
  Transport              Exact transport
  Network mode           Local, LAN or Internet
  Session mode           Relevant host/peer/client mode
  Test result            Pass/fail/blocked/not run
  Reference comparison   Available/not available
  Application            Tested application and version
  Evidence               Evidence and test IDs

Distinguish tested combinations from assumed compatible combinations.

# 20. Project Milestones

  -----------------------------------------------------------------------
  Milestone                           Completion condition
  ----------------------------------- -----------------------------------
  M1 --- Project approved             Charter and governance approved

  M2 --- Requirements baselined       SRS and acceptance criteria
                                      approved

  M3 --- Research environment ready   Reference environments reproducible

  M4 --- Behavioral inventory         Core evidence and interface
  established                         inventories complete

  M5 --- Specifications approved      Evidence and design baselines
                                      established

  M6 --- Architecture approved        Component architecture and threat
                                      model accepted

  M7 --- Engineering environment      Reproducible x86 development
  ready                               pipeline

  M8 --- ABI foundation complete      COM and DLL acceptance tests pass

  M9 --- Legacy API baseline complete DirectPlay 2/3/4 and Lobby declared
                                      scope passes

  M10 --- Protocol baseline complete  Declared protocol interoperability
                                      demonstrated

  M11 --- DirectPlay 8 baseline       Separate DirectPlay 8 criteria pass
  complete                            

  M12 --- Integrated runtime complete End-to-end integration passes

  M13 --- Validation complete         Declared test suite passes

  M14 --- Hardening complete          Security, stress and performance
                                      gates pass

  M15 --- Release candidate approved  Clean build and deployment
                                      validated

  M16 --- Stable release              Documentation and final approval
                                      complete

  M17 --- Maintenance active          Defect and release process
                                      operational
  -----------------------------------------------------------------------

Establish dates and resource estimates after requirements baselining and
initial research. Do not invent estimates before technical unknowns are
understood.

# 21. Required Project Documents

The SDLC blueprint is the governing document. Maintain these separately:

  ID        Document
  --------- ----------------------------------------
  DOC-001   Project Charter
  DOC-002   Software Requirements Specification
  DOC-003   Reverse Engineering Specification
  DOC-004   System Architecture Document
  DOC-005   Detailed Design Specification
  DOC-006   COM and ABI Interface Control Document
  DOC-007   Protocol Specification
  DOC-008   Provider and Transport Specification
  DOC-009   Threat Model
  DOC-010   Software Test Plan
  DOC-011   Test Case Specification
  DOC-012   Requirements Traceability Matrix
  DOC-013   CI/CD and Build Specification
  DOC-014   Release and Deployment Plan
  DOC-015   Maintenance Plan
  DOC-016   Risk Register
  DOC-017   Architecture Decision Record Register
  DOC-018   Evidence Register
  DOC-019   Compatibility Matrix
  DOC-020   Known Limitations Register

# 22. Definition of Project Success

DPlayX Rust succeeds when it provides an independently reproducible,
native Rust implementation of the declared DirectPlay compatibility
scope, with documented evidence of API conformance, ABI correctness,
protocol behavior and application interoperability.

Success is measured by behavior that is correctly specified,
implemented, independently tested, interoperable with reference
implementations, reproducible, secure, documented and maintainable.

Publish the exact compatibility coverage achieved by each release. Never
claim universal application compatibility beyond available evidence.

# 23. Mandatory Engineering Principles

1.  Reverse engineer before assuming.
2.  Document before implementing undocumented behavior.
3.  Verify ABI before higher-level functionality.
4.  Separate DirectPlay generations.
5.  Separate API semantics from protocol mechanics.
6.  Separate protocol mechanics from transport.
7.  Treat network input as untrusted.
8.  Keep unsafe Rust minimal and justified.
9.  Test against the original runtime where possible.
10. Test interoperability against independent implementations.
11. Maintain traceability from requirement to release.
12. Preserve regression evidence.
13. Never hide unsupported functionality.
14. Never claim compatibility without tests.
15. Keep the implementation application-independent.
16. Make every release reproducible.

# 24. Blueprint Approval Statement

This document establishes the proposed SDLC baseline for DPlayX Rust
v1.0.

It defines the mission, compatibility objective, scope, requirements
framework, architecture, reverse-engineering methodology, 18 lifecycle
phases, engineering standards, security controls, verification strategy,
governance, traceability, risk management and release acceptance
criteria.

Approval authorizes formal project initiation and requirements
baselining. It does not establish that the original runtime has been
fully reverse-engineered or that any implementation is complete.

**End of DPlayX Rust SDLC Blueprint v1.0**
