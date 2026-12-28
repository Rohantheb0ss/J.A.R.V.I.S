# Development roadmap

## Local Pilot experiment

Pilot now accepts one prompt for guidance, reviewed desktop actions, single-control mouse clicks, image explanations and paired Chrome actions. Explicit Chrome mouse requests use one guarded Windows click. Extension 1.3.0 adds read-only webpage targeting and readback. The model suggests a route and Rust keeps approvals independent. Live owner checks remain pending.

Pilot now supports interrupting work to dictate a reviewed correction, switching one approved window at a time, a verified Calculator-to-empty-editor handoff and single-image visual guidance. See the [walkthrough](guidance.md#pilot-on-windows) and [verification](verification.md#pilot-mode). Live microphone, real app patterns, physical takeover, mixed monitors and authenticated visual answers still need owner checks. Continuous streaming, unreviewed voice actions, pixel-driven control and unattended switching remain outside scope.

The local [combined desktop experiment](combined-desktop.md) brings these changes together on the optimization baseline for Windows acceptance. Paired Gemini 4 Live delegation supports locally reviewed read-only reasoning and basic readings. Live voice acceptance with Chrome connected is pending. Keep all four source branches until explicit retirement approval. No main integration or release is implied.

The isolated [GUI desktop control experiment](guidance.md#desktop-control-and-takeover) extends 11B's existing UI Automation actions to main chat with exact confirmation and physical takeover. Owner acceptance of the GUI and real-device interruption is pending. No global input injection or automatic resume is planned in this milestone.

**App-wide interaction trial.** The same worktree now includes controlled feedback for Quick Ask, messages, verified tasks, guided learning, timetable review and Settings. Offline examples are in Settings → Appearance → Preview interactions. Native hotkey, voice and external integration acceptance remain separate from synthetic checks.

**Isolated cinematic orb trial.** Home interaction, voice levels and simulated Settings previews are local to `experiment/cinematic-orb`. Owner evaluation of motion, live Gemini timing and integrated graphics cost is pending. This trial does not change the main release or the permissions roadmap.

| Phase | Deliverable | Verification milestone |
| --- | --- | --- |
| 1. Rust terminal foundation | Config, Codex-managed ChatGPT auth, model selection, streaming chat, cancellation, deterministic tests | Clean Windows build and a real authenticated turn. Verify a follow-up and an interrupt from the terminal. |
| 2. First voice milestone | One Gemini Live push-to-talk exchange with native Windows audio. | The owner confirmed hearing a live Gemini reply. |
| 2A. Continuous voice conversation | Multi-turn push-to-talk, streamed replies, interruption, transcripts and session recovery. | The owner verified continuous spoken turns and contextual recall. Confirm the formal five-turn count, Escape followed by another turn, Ctrl+C and live reconnection. |
| Later voice work | Device selection and optional local speech input or output. | Verify each feature when its phase is authorized. |
| 3A. Typed task orchestration | Submit isolated read-only Codex tasks, inspect progress and results, and cancel work through the terminal. | Mocked lifecycle and protocol checks pass. Run the authenticated delegation smoke test and interactive cancel/re-submit check in normal PowerShell. |
| 3B. Gemini task delegation | Gemini 4 Live can submit, inspect and cancel the same read-only tasks as the terminal. | Wire protocol and mock execution pass. Verify spoken delegation, manifest inspection, cancellation, recovery and continued conversation in normal PowerShell. |
| 3C. Independent task execution | Keep conversational turns available during a Codex task. Resolve current and past tasks and deliver each result at a quiet boundary. | Protocol and scheduling fixtures pass. Complete the live voice checklist for conversation, cancellation, recovery and playback without overlap. |
| 3D.1. Native ChatGPT authentication and inference | Official Sign in with ChatGPT for J.A.R.V.I.S., protected profiles, account model catalog and direct streaming text. | Owner verified plan consent, model discovery, retained sign-in and authenticated `JARVIS_NATIVE_OK`. Live follow-up, cancellation and inference with Codex deliberately unavailable remain open. |
| 3D.2. Native agent engine | Standalone Rust tool loop with namespaced ChatGPT functions, explicit file grants, cancellation, limits and usage aggregation. | The owner verified the live calculation returned `8256` after a second model turn. Live multistep, cancellation, denial and Windows link checks remain open. |
| 3D.3. Native agent integration | Gemini delegates to native ChatGPT by default through the shared task manager. Codex is optional and selected explicitly. | The owner verified authenticated native ChatGPT voice delegation, multistep execution and cancellation. Retest acknowledgement and result narration on the updated build. Explicit spoken Codex acceptance remains separate. |
| 4A.1. Native Windows system awareness | Dynamically advertised read-only Windows resource, process, drive, app and desktop tools through the native registry. Separate local grants cover detailed inspection and titles. | Exercise the native APIs and permission controls, then verify authenticated model-driven tool selection, composition and recovery with typed objectives. |
| 4A.1B. Unified natural-language interaction | Prefix-free terminal conversation with bounded context and shared task actions and grants for text and Gemini Live. Slash shortcuts remain available. | The owner verified typed delegation, follow-ups, cancellation, replacement, conversation recovery, separate window-title denial and native hard-link/junction denial. Read-only voice delegation, recall and cancellation also passed authenticated owner testing. |
| 4A.2. Native Windows control | Typed-only registered app launch, window management and master playback control with separate grants, readback and emergency stop. Graceful close remains disabled. | Complete authenticated typed permission, approval, action, cancellation, replacement and uncertain-outcome tests. Keep spoken actions disabled. |
| 4A.3A. Runtime permissions | Task, temporary and session leases. Local approval, expiry and revocation. | Owner verified task approval and request expiry. Retest consecutive grants with the capability-discovery fix. |
| 4A.3B. Intelligent filesystem inspection | Bounded search, metadata, logical size summaries and authorized text excerpts. | Owner verified a partial Downloads scan using metadata only. Retest discovery and grant isolation live. |
| 4A.3C. Controlled filesystem modification | Experimental typed plans for create, append, copy, move and rename. Separate local action confirmation, identity checks and conflict rejection. | Complete authenticated acceptance with disposable fixtures and outstanding Phase 4A.2 checks before general enablement. Recycling and overwrite stay disabled. |
| 4B. Intelligent browser automation | Experimental isolated Chrome, same-origin page assets, one scoped approval for navigation and readback, optional headless research and disposable fixture interactions. | Owner verified isolated Chrome launch and public navigation. Retest styled rendering, one-approval readback, headless operation and end-to-end research in normal PowerShell. |
| 4C. Visual computer use | Experimental typed inspection, local client capture and verified UI Automation actions in an owned fixture. | Native fixtures passed. Authenticated fixture acceptance and image inference compatibility remain open. |
| 4D. Execution reliability, daily permissions and optimization | Local daily filesystem grants, grouped approvals, bounded routine plans, better Windows launch evidence and measured context overhead. | Owner verified daily grant, creation, restart, rename, desktop isolation and revocation. Calculator and other deferred cases remain open. |
| 5. Persistent intelligent memory | Opt-in local SQLite and FTS5, scoped facts and preferences, corrections, deletion, native task experiences and shared typed and voice tools. | Deterministic storage and mocked provider fixtures verified. Complete authenticated restart, correction, deletion and shared voice acceptance. |
| 5B. ChatGPT memory migration | Local curated summaries and selective conversation JSON import, optional consented extraction, checkpointed review and atomic merge into ordinary memory. | Complete the combined synthetic and authenticated memory acceptance. Direct ZIP handling and import-wide rollback are deferred. |
| 6. Advanced autonomy | Reviewed goal plans, durable checkpoints, reusable workflows, bounded unattended reminders, native readings and experimental research provenance. | Verify safe recovery, unattended consent, source evidence and local resource use. Live provider planning and public browser acceptance remain tracked separately. |
| 7. Extensible skills | External data-only packages, local review and installation, metadata discovery and just-in-time tool loading. | Verify custom package selection in an authenticated terminal and keep permission enforcement in the existing broker. |
| Later desktop interface | Lightweight UI for voice, task progress, history, notifications, settings and tray. | Prioritize mature functionality and verify routine workflows before UI polish. |
| 8. Web search and information retrieval | Native typed-assistant research with Brave Search, bounded public HTTP(S) page reads, and citations from returned sources. | Verify live tool selection, scoped approvals, provider access, source readback and citations in a local terminal. |
| 8.1. Exa search integration | Exa Auto is the primary search provider, with configurable Lite, optional Brave, same-turn search reuse and cost tracing. | Verify authenticated Exa Auto and Lite searches, provider-specific approval, and keyless WinHTTP page reads. |
| 9. Document understanding | Approved local PDF, Word, Excel, CSV, text and Markdown extraction, search, comparisons and source citations in the typed assistant. | Verify multi-document reasoning and permission denial with the authenticated assistant in a local terminal. |
| 10A. Google Workspace reads | Owner verified OAuth, Gmail search and body summarization, Calendar listing and availability, combined reasoning and permission denial. | The owner later verified populated Calendar conflict handling in Phase 10B. |
| 10B. Workspace actions | Opt-in, locally confirmed Gmail drafts, sends, replies, forwards and owned Calendar event changes. | Owner passed core authenticated write and denial checks. Optional workflows remain deferred. |
| 10C. Personal productivity | Bounded triage, briefings, slot comparison, short-lived references, reviewed reminders and restricted research and document workflows. | Owner exercised briefings and scheduling. Conversational draft revision failed on that build. Optional workflows remain deferred. |
| 10D. Engineering refinement | Content-free inference measurements, private document history, bounded document search workers, compact public evidence, partial Gmail handling and batched local reminders. | Owner verified 337 routine tests and authenticated greetings in all three Workspace modes after the separate SSE fix. |
| 10D.1. Workspace usability and reliability | Foreground session and daily policies, structured confirmations, draft continuity, bounded discovery and consistent calendar display. | Windows verification passed with 346 passed, zero failed and 32 ignored. The owner verified session permissions and existing-draft revision without mail delivery or extra approvals. See [verification](verification.md). |
| 10E. Public release preparation | Repository privacy audit, source and configuration review, public documentation and credential-free Windows CI. | Owner publication, license approval and provider distribution reviews remain open. See [distribution requirements](distribution.md). |
| 10F. Microsoft Teams integration | Deferred by the owner. | No implementation scheduled. |
| 11A. Native Windows application and UI inspection | Read-only desktop discovery and locally approved, per-window accessibility metadata. | Owner verified hosted Scientific Calculator inspection. Individual Trigonometry and Function entries were unavailable. |
| 11B. Native Windows desktop interaction | Direct typed requests, reviewed UI Automation actions in one approved window, and local state verification. | [Owner verified Calculator entry, readback, Clear and revocation](verification.md#phase-11b-calculator-acceptance). |
| 11C. Visual intelligence | Single-window client capture, separate transmission approval and tool-free visual interpretation alongside accessibility labels. | Owner verified capture and Sol vision in FxSound and UniLauncher. |
| 11D.1. Desktop routing and navigation | Foreground workflows, separate action and screenshot approvals, UI Automation navigation and reinspections. | Owner verified routing, Sol vision and expansion. The combined run stopped before selection and scrolling. |
| 11D.2. Reliable desktop execution | Track remaining actions, verify progress and compact desktop evidence. | [Combined UniLauncher acceptance](verification.md#phase-11d2-owner-acceptance) deferred by owner. |
| 11E. Storage and system intelligence | Approved metadata surveys, optional Everything CLI search, hardware and application discovery. | [Owner drive demonstration](verification.md#phase-11e-storage-and-system-intelligence) pending. Live index compatibility remains unverified. |
| 11F. File management and attention | Scoped deletion batches, session and trusted folders, and native Windows attention notices. | [Verification and owner acceptance](verification.md#phase-11f-file-management-and-notifications). |
| 11F.1. Live acceptance corrections | Private notification routing, Recycle Bin inspection and a combined file-plan path. | [Verification and owner retest](verification.md#phase-11f1-live-acceptance-corrections). |
| Engineering refinement | Compact requests, local queue acknowledgements, receipt retention, Unicode indexed search and scoped Shell inventory. | [Measurements and owner retest](verification.md#engineering-refinement). |
| 11G. Google Maps | Maps integration. | Deferred. |
| 12. Paired Chrome | Opt-in existing-profile connection, scoped tab comparison, verified DOM actions and approved PDF downloads. Isolated research remains separate. | Owner verified pairing, comparison and approved navigation. Live PDF transfer remains pending. [Verification](verification.md#phase-121-browser-efficiency-and-execution-awareness) |
| 12.1. Browser efficiency and execution awareness | Targeted evidence reuse, explicit active-tab status and locally verified approval receipts. | [Verification](verification.md#phase-121-browser-efficiency-and-execution-awareness) |
| 12.2. Consolidated reliability | Desktop reinspection, scoped ES compatibility, Chrome reference recovery and pairing diagnostics. | [Verification and owner acceptance](verification.md#phase-122-consolidated-reliability) |
| 13A. Worker foundation | Explicit, bounded sequential plans on the existing task worker, with verified step results and cancellation. | Implemented and verified on Windows. [Local demonstration](verification.md#phase-13a-worker-foundation). |
| 13B. Native tool integration and typed evidence | Memory, CPU and storage inspection through the native registry, with typed results available to later steps. | Implemented and verified on Windows. [Local demonstration](verification.md#phase-13b-native-inspection-and-typed-evidence). |
| 13C. Persistent checkpointing and safe recovery | One opt-in, user-protected checkpoint for predefined read-only plans, with explicit resume, historical evidence and fresh authorization checks. | [Verification and local demonstration](verification.md#phase-13c-worker-checkpoint-recovery). |
| 13D. Crash recovery and reliability | Process crash tests, stronger record validation, bounded staging cleanup and cancellation checks around commits. | [Verification](verification.md#phase-13d-crash-recovery-and-reliability). |
| 13E. End-to-end read-only workflow | Approved folder inventory, deterministic summary and opt-in recovery of aggregate evidence. | [Windows owner acceptance and automated verification](verification.md#phase-13e-read-only-folder-workflow). |
| 13F. Model-directed read-only planning | First-response proposals for local system readings or a scoped folder inventory. Rust validates and runs them using the existing worker. | [Authenticated Windows owner acceptance and automated verification](verification.md#phase-13f-model-directed-read-only-workflows). |

Phase 13G.1 [local profiling and verification](verification.md#part-1-local-results) covers request sizing, history trimming, task snapshots and worker timings. Live token and response-quality comparisons remain pending. Broader workflow capabilities need separate design and verification.

Phase 13G.2 [integration profiling](verification.md#phase-13g-part-2) covers Windows inventory, scoped Chrome transport, checkpoint classification, release startup, resource stability and failure recovery. The owner subsequently verified two Sol Medium workflows.

Phase 14 [desktop preview](verification.md#phase-14-desktop-preview) adds an optional Tauri workspace, floating orb, Activity Console, chat, voice controls and read-only worker cards. Live GUI provider acceptance, extended resource profiling and physical multi-monitor checks remain open.

Voice uses explicit push-to-talk and half-duplex Windows audio. Future integrations build on the shared task lifecycle and native tool registry with separate authorization and live verification.

## Phase 4D benchmarking

Use equivalent Windows tasks, hardware and models where supported when comparing J.A.R.V.I.S., Hermes Agent and OpenClaw. Record idle CPU and memory, startup time, voice latency, task completion rate, tool calls and token consumption. Exercise permission reliability, failure recovery, rejection of unauthorized operations and Windows app coverage on comparable tasks. Disclose differences in models and capabilities and report measurements before making comparative claims.

Phase 4C requires authenticated fixture acceptance before expanding scope. Compare desktop, filesystem, browser and voice behavior with equivalent approved test cases.

## Later adaptive intelligence proposal

Explore outcome feedback, reusable skill discovery and user-approved capability improvements. Authorization rules and security boundaries remain under trusted application control. The assistant cannot modify them autonomously.

The owner authenticated core Phase 5 recall, correction and forgetting, plus Phase 5B summary and historical imports. Automatic retention, private-session and shared voice acceptance remain open.

Phase 6 uses a serialized worker, workflow revisions and independent unattended approvals. MCP, external account integrations, cross-mode report writes and visual control outside the owned fixture remain deferred. Phase 7 adds [local skills](architecture.md#extensible-skills).

## Desktop continuity milestones

| Milestone | Implemented locally | Acceptance still needed |
| --- | --- | --- |
| 15A | Capability readiness, isolated Public web and productivity, searchable tasks and profile-bound notebook recall with Chrome connected in Pilot | Live recall, provider selection and opt-out with disposable notes |
| 15B | Reviewed task-to-skill drafts, edits and one-revision restore with separate enablement | Live discovery of a reviewed procedure |
| 15C | Mixed read-only plans, visible checklists, opt-in desktop recovery and reviewed guide continuation | Authenticated mixed plan and a real multi-step guide with a changed control |

See [verification](verification.md#phases-15a15c). Automated self-editing, unattended desktop execution and recovery of mutations remain outside these milestones.

## Desktop milestones 15D–15G

| Milestone | Local implementation | Owner checks pending |
| --- | --- | --- |
| 15D | Bounded earlier reply excerpts, task-aware tool discovery, content-free request metrics | Real provider follow-ups, task selection, actual token and quality comparison |
| 15E | Find a control, compare approved window observations, state-aware guidance | Changed layouts, highlighting and fresh action review on a real application |
| 15F | Local schedule drafts, exact approval, pause, session runner with Chrome connected, inbox and last result | Disposable reminder and Windows notification delivery |
| 15G | Opt-in full recording and audio review in Gemini, selected-frame ChatGPT vision and 3D exports | Check timestamped speech and scene changes on a disposable recording, then reopen saved files in Windows |

Earlier 15A–15C live checks remain deferred. Phase 15H has been dropped from the roadmap.
