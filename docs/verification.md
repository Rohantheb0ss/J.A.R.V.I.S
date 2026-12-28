# Verification status

## Tools section navigation · Pilot

- Tools and Settings share pane-only scrolling. A new regression first reproduced the missing Tools highlight. Edge also reproduced the selection switching to Automation at the very end of a scroll to Permissions or Checkpoint. The final checks retain the chosen section even when multiple headings stop at the same scroll offset.
- Windows frontend suite passed 261 tests across 19 files, zero failures or skips. TypeScript and Vite passed with the existing bundle-size warning. The isolated Edge test (`node --test tests/chart-settings.cjs`) passed 1/1 at 1140×770 and 780×620, with unchanged sidebar, header and composer geometry. Additional Edge checks ran all six Tools links using normal and reduced motion, redirected a moving scroll and interrupted it with the wheel and keyboard. Synthetic Tools status only, no extra backend invocations during navigation.
- Rust formatting, locked desktop all-target Clippy with warnings denied, Windows desktop build, embedded frontend check and GUI help passed. This change is frontend-only. The Rust test counts below are from the earlier chart verification.

## Chart exports and Settings navigation · Pilot

- Windows frontend verification passed 260 tests in 19 files with two Vitest workers. TypeScript and Vite passed with the existing large-chunk warning. The optional `node --test tests/chart-settings.cjs` regression passed (one test, no skips). Run after building the frontend, with Playwright resolvable from Node and Microsoft Edge installed.
- Edge 159.0.4402.78 ran the production bundle with synthetic assistant events, local-only asset routing and a disposable browser-private file destination in place of the picker. All nine Settings links, redirection during scrolling, wheel interruption, keyboard movement, Windows motion emulation and the app setting passed. The sidebar, header and prompt kept the same rectangles at 1140×770 and 780×620. Returning to Shortcuts in the narrower layout leaves the heading 14 CSS pixels below the pane top, accounting for the extra Settings title. A reduced-motion issue that selected the last link for several bottom headings was reproduced and fixed. Cross-page Exa setup focuses the heading.
- Changed the theme, switched bars to a line, hid one series and zoomed seven days to four. Opened the opaque PNGs in chat (1244×804), Quick Ask (556×684) and Pilot (650×684). The plot, gap, title, visible legend, labels, units and source/partial notes matched, with no controls or other window content. All three CSV files were byte-identical. PowerShell Import-Csv matched seven rows and both series, including an empty value and -2.7600123456. No new model or tool dispatch occurred. Quick Ask sent its existing motion events. Component fixtures also cover delegated results, unsafe text, discontinuities, failed writes, cancellation and cleanup.
- Rust tests ran offline and single-threaded from a disposable copy outside the protected source directory. Desktop passed 672 (667 unit plus 5 integration), default passed 492 (487 plus 5). Each had zero failures and 35 ignored. The suites overlap. Chrome fixtures passed 15. Rust formatting, both all-target Clippy checks with warnings denied, both Windows builds and diff checks passed. The final Windows app includes the updated Vite bundle. Verified gui help and all nine running flags, Quick Ask and the new Settings highlight locally.
- An isolated WebView2 probe confirmed Save As API availability at the local application origin. Actual OS path selection, overwrite prompts and authenticated response generation remain owner checks. Try a small numeric Markdown table, choose Show chart, change the visible series, export each format to a disposable destination and cancel a repeat save. Existing Chrome pairing was disconnected on relaunch. The saved reconnect record was left in place.

## Pilot physical Chrome clicks

- Windows, locked offline dependencies, shared Cargo target and a single Rust test thread. Isolated suites outside the protected worktree matched all 288 checked runtime, build and test inputs. Focused desktop checks passed 124 with 4 ignored. Desktop passed 672 (667 unit and 5 integration), 35 ignored. Default passed 492 (487 unit and 5 integration), 35 ignored. Zero final failures. These suites overlap.
- Frontend passed 249 tests in 18 files. TypeScript and Vite passed with the existing chunk size warning. Chrome fixtures passed 15. Rust formatting, default and desktop all-target Clippy with warnings denied, default and desktop Windows builds and git diff --check passed.
- The new panel tests first failed on the extension-only behavior. An initial duplicate-title test indexed beyond the synthetic tab list and was corrected to append a distinct tab. On another run the visual fixture rejected a changed window observation and five tests encountered its poisoned test lock. Focused and full desktop reruns passed with unchanged safeguards.
- Simulated route and browser tests cover the ordinary extension path, explicit physical request, session versus single-use action reviews, denial, Stop, stale or ambiguous controls, document targeting, viewport bounds, overlays, link destinations, checkbox state changes and refusal to fall back. Tests do not inject real Chrome input.
- Verified the desktop build dependency record for this Pilot checkout and index-C6gKO5E5.js. Checked gui --help, the installed binary hash (C2900F0A prefix), the running GUI with all nine flags, the new Pilot help, Sol Medium, Chrome connected and the Quick Ask binding. Owner keyboard activity was in progress, so no live Quick Ask activation was attempted. No personal browser actions or authenticated inference. Live prompt routing, cursor motion and readback remain owner checks. Page probes need the matching 1.3.0 extension. See [Pilot](guidance.md#pilot-on-windows).

## Single-prompt Pilot

- One typed or dictated prompt replaces the method buttons. The selected native ChatGPT model proposes one route. Window contents stay out of the routing turn. All action, capture and image transmission decisions remain separate. See [Pilot on Windows](guidance.md#pilot-on-windows).
- Local Windows fixtures with locked offline Cargo dependencies, one Rust test thread and a shared target. The test copy outside the protected worktree matched all 277 checked Rust, Tauri, Cargo, extension, frontend source and test inputs. Frontend passed 247 tests across 18 files, including 31 Pilot tests. TypeScript, Vite, formatting, all-target Clippy with warnings denied for both feature sets and all 13 extension tests passed.
- Focused desktop checks passed 120 with 4 ignored. The first focused run had 119 passes and one Windows access denial when replacing a temporary executable in the Chrome reconnect fixture. It passed unchanged on rerun and in the full desktop suite. Desktop passed 668 with 35 ignored. Default passed 492 with 35 ignored. No failures on the final runs. Suites overlap.
- Mocked model and owned-window tests cover the strict tool choice, minimal context, retirement before inspection and blocked execution. Mocked panel tests cover the single prompt, launch restrictions, physical click disclosure, Chrome isolation, emergency Stop while routing, separate image sharing review, denied transmission, late replies and no retry of a failed action. Authenticated route quality, actual Chrome New Tab using extension 1.2.0 and physical clicks remain owner checks.
- The default and desktop Windows builds passed. The desktop dependency record referenced the Pilot checkout and index-BtBdwvUM.js. Verified the installed SHA-256 against the new executable and checked gui --help and all nine launch options. The shared desktop-live GUI showed the new Pilot help, Sol Medium and Chrome connected. The Quick Ask binding was visible, but user input interrupted the shortcut check. No prompt, audio, real mouse action in Pilot or browser task was submitted.

## Pilot mouse, targeting and paired Chrome

- Windows MSVC, locked dependencies, one Rust test thread and one shared build directory. The 264 Rust, frontend source, extension and Cargo inputs checked against the disposable test copy matched. Frontend passed 240 tests across 18 files. TypeScript and Vite built. Extension fixtures passed 13 tests.
- Focused Pilot, guidance, takeover, Chrome and application UI tests passed 118 with 4 ignored. Full desktop passed 666 with 35 ignored. Default passed 492 with 35 ignored. Zero failures. These suites overlap. Formatting, default and desktop all-target Clippy with warnings denied, both Windows builds and the diff whitespace check passed.
- The reported Chrome failure followed Windows inspection approval. The earlier Act path always started Windows accessibility inspection and the paired tool lacked a destination-free New Tab action. The precise UIA object that went stale on the owner's machine was not recorded. Chrome Act now bypasses that dependency, requests normal browser approval and reports a new tab only on matching extension readback. Chrome fixtures cover rejected arguments, incognito, inactive readback, missing support, isolation, Stop and a matching verified receipt.
- Native tests used disposable windows, synthetic controls and mocked providers. Tests covered path changes, ambiguous and moved targets, interrupted work, session generation, independent screenshot decisions and pointer role limits. Real cursor injection is disabled in test binaries. No owner Chrome pages, live inference, microphone or real user actions were used in the automated checks.
- Owner acceptance remains open for a real Chrome New Tab with paired extension 1.2.0, Locate on an approved image, and a physical click and takeover in a harmless app. See [Pilot on Windows](guidance.md#pilot-on-windows). Window identity, privacy and occlusion failures still block operations. There is no guarantee that an input already handed to Windows or Chrome can be withdrawn.
- Local launch check verified bundled asset index-BDvkJyto.js, compiled GUI help, all nine supported launch gates and the installed executable hash. The shared Pilot GUI opened and responded. The existing Chrome relay process stayed up. With focus elsewhere and no accessible status text, Chrome reconnection and the live Quick Ask hotkey remain unconfirmed for this launch.

## Pilot · Four features alongside paired Chrome

- Local Windows MSVC checks passed. Frontend 237 passed, Chrome extension 12 passed, TypeScript and Vite built. Rust formatting, default and desktop all-target Clippy with warnings denied, locked default and desktop builds, and Git whitespace checks passed.
- A byte-verified source copy outside the protected worktree used one Rust test thread. Default suite 491 passed, 0 failed, 35 ignored. Desktop suite 657 passed, 0 failed, 35 ignored. The desktop count includes the focused tests (66 passed, 0 failed, 2 ignored). Suites overlap.
- Synthetic provider responses and local pipe fixtures checked standalone Public web routing, rejection of injected calls, separate web approval, denial, stale connections, profile-specific tool-free notebook recall, disabled reminder staging and goal reads. A paired checkpointed folder fixture required a fresh metadata decision, stopped on denial and restored the 115-byte inventory as historical with zero repeat scans. No authenticated inference, real searches or account writes.
- Local launch smoke check verified the Pilot bundle, executable hash and all nine supported capability switches. Chrome reconnected without pairing again. Ctrl+Alt+Space opened Quick Ask and Escape dismissed it.
- Live provider acceptance remains with the owner. While paired, try **Tasks → Pause after step one** for CPU and memory, then **Tools → Resume**. Review **Save summary** on the completed task, opt into notebook recall and ask about the saved checklist. Ask separately for an overview of local goals and reminders. Finally enable **Tools → Public web**, request an Exa search and review the exact query. Turning off Public web restores notebook and desktop availability without disconnecting Chrome.

## Quick Ask glide and provider key settings · Pilot

- Quick Ask uses a damped glide with fractional movement. Tests cover acceleration, one-pixel moves, equal elapsed time at different frame rates, monitor bounds and holding still over controls. With a simulated 1,000 px horizontal step and 16 ms frames, the first update moved 18 px versus 142 px previously. This is a calculation from the motion functions, not a live latency measurement.
- Settings separates protected storage, the selected key source and live service state. Session keys take precedence over Windows storage, then environment variables. An unreadable store blocks environment fallback. Credential errors preserve the last confirmed status. Synthetic tests cover both providers, unreadable records, cancellation, replacement, failed changes, removal, source precedence and Chrome restrictions.
- Frontend 235 passed, 0 failed. TypeScript, Vite, formatting, desktop all-target Clippy with warnings denied and the locked Windows desktop build passed. The byte-verified fixture copy outside the protected worktree passed 17 focused tests. The single-thread desktop suite passed 651, failed 0, ignored 35, including the focused tests.
- Windows smoke check confirmed the updated shared Pilot build with nine launch gates, Chrome reconnect, Ctrl+Alt+Space and Escape. Settings showed both saved indicators, hidden inputs, separate voice and Public web states and the Chrome restriction. No real credentials were changed or validated against providers. Physical pointer feel remains for owner review.

## Quick Ask cursor tracking · Pilot

- A focused, empty Quick Ask trails the pointer. The bar holds at its controls and during drafts, dictation and replies. Only quantized gaze direction reaches the orb. Reduced motion disables both effects. Blur and dismissal stop tracking.
- Frontend 231 passed, 0 failed. TypeScript, Vite, formatting, locked desktop all-target Clippy with warnings denied and Windows desktop compilation passed. In the byte-checked fixture copy outside the protected worktree, 7 focused tests passed. The single-thread desktop suite passed 648, failed 0, ignored 35. This includes the focused tests.
- Windows smoke check at the shared Pilot path with all nine GUI gates enabled confirmed Chrome connected, Ctrl+Alt+Space opened Quick Ask and Escape returned to Home. No prompt or microphone used. Gaze, easing, anchoring, motion preferences and cleanup have automated coverage. Check movement with a physical mouse and transitions between differently scaled monitors separately.

## Windows build switching and Chrome reconnect

- PowerShell 7 `./tests/desktop-stage.ps1` passed with a disposable linked worktree, A → B → A switching, shortcut validation, a stale digest and a competing installation lock. Windows also invoked a generated shortcut in a disposable repository with the GUI launch argument removed and staged the expected fixture. Real Pilot → Combined → Pilot staging at the shared path also passed SHA-256 checks and `gui --help` on each switch (nine preview flags).
- The Windows reconnect regression exercised three successive application processes using images staged from two directories, one retained relay, real local pipes and DPAPI with a synthetic peer. Focused desktop Chrome tests passed 21, failed 0, ignored 1. The locked single-thread desktop suite passed 635, failed 0, ignored 35 in the disposable verification checkout. Formatting and desktop all-target Clippy with warnings denied passed. Both Chrome extension suites passed 17 tests in total with no failures or skips.
- Live acceptance remains separate. Quit the GUI, open a named shortcut, opt into reconnect and pair once at the shared path. Keep that profile open, quit and use the other shortcut, then switch back. Expect **Connected** without another code and fresh approvals for tab access and actions. Disconnect or revoke and confirm that restarting does not restore access. These checks use the owner’s extension and were not automated.

## Pilot mode

### Voice steering, window handoff and visual guidance · local experiment

Windows MSVC, Rust 1.100.1, Node 24.14.1, PowerShell 7.7.0. Continued the existing dirty Pilot worktree on `ca6f5dc`. Locked offline builds shared one target with dev symbols and incremental compilation disabled. Rust tests used one thread and the disposable location outside the protected worktree (311 files and current frontend assets byte checked for the desktop run). The independent review led to checks for stale drafts, microphone ownership during selection, provisional event routing, expired transmission review, numeric substitution and stale continuation across windows.

| Check | Passed | Failed | Ignored |
|---|---:|---:|---:|
| Default Rust | 491 | 0 | 35 |
| Desktop Rust, including integration tests | 646 | 0 | 35 |
| Pilot, guidance, takeover, voice and paired subset of desktop | 121 | 0 | 3 |
| Frontend, 18 files | 228 | 0 | 0 |
| Chrome | 17 | 0 | 0 |

Both builds, both all-target Clippy runs with warnings denied, formatting, TypeScript, Vite and the disposable Windows staging regression passed. Vite still warns about large chunks. Checked the Pilot dependency path, bundled assets and nine flags from the compiled GUI help. Desktop EXE 35,240,960 bytes, shared target 2,161,347,699 bytes. The earlier Pilot measurements below predate these changes.

* Owned Win32 test windows and simulated provider responses exercised the approval path, a stopped sequence and late results. The transfer fixture simulated a verified Calculator number, retired one window, checked stale references, denied a revoked write and verified real UIA insertion into a second same-title blank edit. The visual fixture used an owned client, fixture visibility override and mock vision response. Denial of capture or transmission made zero image requests. The accepted case used a single 21,503-byte serialized request and reported uncertainty. No live account, user-app capture, user audio or external action was used in these tests.
* In a local Edge preview with synthetic bridge data, inspected idle, approval, partial dictation, picker and image review at 410 × 366 (1×) and 320 × 240 (1.5× with reduced motion). No off-panel controls in these ten states. Long content scrolls. This does not verify real-device mic timing, window placement or foreground behavior.
* Three standalone Windows test invocations each, milliseconds including process startup and teardown. Before → after (after compilation): mock serve 2484/1203/1126 → 1708/1588/1635, empty edit 607/602/551 → 803/827/728, interrupted sequence 646/646/647 → 809/806/803. New two-window fixture 1286/1313/1313, capture/deny/share fixture 2459/2511/2480. These include UIA, mock decisions and assertions, not an isolated switch time. During a separate pass overlapping compilation, two local preview preparations took 513 and 514 ms. Four mock requests and one dispatch in the serve test, serialized bytes 5329/6271/6305/6341 → 5805/6747/6781/6822. Extra handoff instructions and evidence cost bytes. No token or speed benefit inferred.
* Stop signal 0.4–40.8 µs (16 Rust session samples). Simulated blocked worker, 12 trials from trip start to next dispatch rejection 0.5–3.7 µs, released thread joined by 47.4–135.5 µs. Excludes the hold threshold, IPC, network, approvals and real application retirement. The actual native call can take longer and may finish. No automatic rerun.
* One standalone three-test process during compilation, 53 process samples about 80 ms apart including startup. Observed peak working set 38,563,840 bytes, 18 threads, 357 handles and 4.80 CPU seconds over 5.18 seconds. Previous idle GUI host, three one-second intervals, 40,574,976 working-set bytes, 23 threads, 401 handles and no measured CPU increase. These exclude WebView child processes. No long-run leak, GPU, live audio or comparative speed claim.

The new GUI opened from the shared Pilot shortcut with all nine supported owner flags and SHA-256 `CBED82B9B0F359D896F30F349826C4898BDF41A0E5EA7D6C646C320D1F4AC867`, matching the built executable. Combined's shortcut digest was unchanged. After startup three one-second samples of the new GUI host showed 40,595,456 working-set bytes, 23 threads, 369 handles and no measured CPU increase. The old app showed a local session and disconnected Chrome. Window occlusion made visual verification unreliable. Automatic review blocked a hotkey test. New-session Chrome status, Quick Ask, Pilot activation and pairing remain unverified.

Pending [owner checks](guidance.md#owner-check) include live partial speech timing, physical interruption, real Calculator and Notepad pattern support, authenticated answers, overlay exclusion and mixed-DPI changes.

### Earlier single-window baseline

Local Windows MSVC experiment on `experiment/pilot-mode`, based on combined `ca6f5dc443a0c53853f0a8547f42d8cd6634b8f0` plus all 23 unstaged combined edits. The original checkout's branch, status, 301 file hashes and local instructions matched its pre-work snapshot. No source commit, merge or publication. See [owner checks](guidance.md#owner-check).

Rust 1.100.1, Node 24.14.1. Used locked offline Cargo, one test thread, no debug symbols or incremental compilation and one reusable target. The protected worktree is under .codex. Rust tests ran from a disposable copy outside that path with the same 307 source files and built assets, byte checked. Formatting, lint, frontend, extension and builds ran from Pilot. No ignored checks were enabled.

| Check | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Pilot, Guide, takeover, voice and paired subset (included below) | 110 | 0 | 3 |
| Rust desktop (630 unit + 5 integration) | 635 | 0 | 35 |
| Rust default (486 unit + 5 integration) | 491 | 0 | 35 |
| Vitest, 17 files | 216 | 0 | 0 |
| Node Chrome session and ratings | 17 | 0 | 0 |

Formatting, both all-target Clippy runs with warnings denied, TypeScript, Vite and both Windows builds passed. Verified `gui --help`, the Pilot Rust dependency path and the bundled Pilot and App assets. The desktop development binary is 35,130,880 bytes. The shared Cargo directory was 2,158,334,052 bytes after both builds.

The first owned UIA run found mismatched physical and virtual rectangles at 125% scaling. Dispatch now enters the same per-monitor DPI context as the observation. The final run includes exact empty-edit readback, interrupted calls, stale ticket rejection and all 15 Pilot-specific Rust cases. The mock native provider drives the real desktop serve loop and approval events against an owned window. It covers denied inspection, a new approved objective, rejected stale decisions, one verified button press and a cancelled late proposal. It uses simulated local decisions and input. The controlled pause between calls is test-only. Calculator operand checks for 172 × 48 and final display validation are deterministic fixtures, separate from the live app.

The independent review led to tests and fixes for the Resume sentinel, excluding declined goals from later model requests, distinguishing an Equals result from an unchanged operand, stale UI notifications and Stop shortcut display. The native review now samples the Windows input time before panel placement and checks it after arming. Neither the real hardware response time nor the interval between physical release and receipt of the native command is established by simulated input.

### Pilot measurements

Three sequential launches per owned Windows test binary filter, elapsed milliseconds including process and fixture startup, outside compilation. These are local workflow samples, not per-action latencies.

| Filter | Combined | Pilot |
| --- | --- | --- |
| Exact desktop approval and takeover | 2062, 2032, 2030 | 1966, 1969, 2014 |
| Prevent the next dispatch with a held call | 58, 49, 46 | 52, 49, 50 |
| Shortcut conflict and release | 45, 43, 41 | 44, 40, 46 |
| Pilot desktop serve workflow | — | 1641, 1658, 1701 |
| Pilot empty editor | — | 880, 836, 832 |
| Pilot inter-call takeover | — | 897, 916, 881 |

A separate pass during compilation took 3429–3524 ms for the exact desktop fixture. Do not interpret the differences as a demonstrated speedup. The Pilot serve test made four mocked requests of 5329, 6271, 6305 and 6342 serialized bytes with one native dispatch. No live token counts or model latency were measured.

Headless Edge, built bundle, mock IPC and synthetic content at 410 × 326 CSS pixels (1×) and 320 × 240 (1.5×, reduced motion). Prompt focus and approval controls fit both. At 410 × 326 the median / p95 requestAnimationFrame interval was 16.69 / 16.80 ms at idle (51 intervals) and 16.70 / 16.80 ms with simulated level events (101 intervals). This measures browser scheduling only. No microphone or GPU benchmark.

Windows launch with all nine owner flags returned a window handle after 991 ms in one sample. Ctrl+Alt+P from the main J.A.R.V.I.S. window produced a Pilot title after 298 and 377 ms including automation and enumeration, without measuring editable readiness. Escape closed the first panel. Ctrl+Alt+Space opened Quick Ask in the new build. The previous combined app showed Chrome connected. Pilot last showed Local session. Reconnect checks the executable path, so a different checkout may need fresh pairing. No account or approval was granted.

Four native process samples about two seconds apart excluded WebView2 children. Combined recorded 37.9 MiB working set, 26–27 threads, 398 handles and 0 ms additional CPU time over 6122 ms. Pilot recorded 49.3–49.4 MiB, 31 threads, 602–626 handles and 94 ms additional CPU time over 6115 ms. These were different process ages and panel states on an occupied laptop. This is not an isolated measure of overlay cost.

Pending owner acceptance includes foreground restoration, native visual placement across monitors, live emergency stop, hardware takeover, Calculator, Notepad editor compatibility, Gemini dictation, provider-driven steering and extension pairing. No real provider, credentials, private application operations, or user recordings were used in automated tests.

## Combined desktop with Chrome connected and voice delegation

Local changes on `experiment/combined-desktop` after `ca6f5dc`. Windows x64 MSVC, Rust 1.100.1 and Node 24.14.1. Locked offline Rust tests used a byte-verified disposable copy outside the protected .codex tree, one test thread and the shared Cargo target. Builds and lint ran from the combined worktree.

| Check | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Voice, paired routing, scopes and takeover subset | 64 | 0 | 3 |
| Desktop Rust | 620 (615 unit + 5 integration) | 0 | 35 |
| Default Rust | 491 (486 unit + 5 integration) | 0 | 35 |
| Vitest | 202 in 16 files | 0 | 0 |
| Chrome session and Ratings | 17 | 0 | 0 |

Formatting, both all-target Clippy runs with warnings denied, both Windows builds, TypeScript and Vite passed. Existing Vite chunk warnings remain. Tests used a simulated extension peer and model, an owned Windows UI Automation window and temporary folders. They cover paired Gemini delegation gating, orb and microphone controls, scoped folder approval, denial, cancellation, revocation, local-only task details, isolated desktop routing and takeover.

The paired voice fixture queued a calculation, awaited review and returned 8,256 through a mock native model. Injected browser and file permission calls failed. Tests covered fresh approval for a revision, denial, cancellation, revocation, replay, unsupported providers and other sessions' task IDs. Only the approved objective reached the executor. The first focused run caught obsolete revision wording. The final setup test checks the exact five Gemini functions and the fresh approval requirement.

Local smoke check: verified the combined GUI assets, `gui --help` and all nine capability flags on the launched process. Chrome reconnected automatically. Ctrl+Alt+Space opened Quick Ask and Escape dismissed it. No live inference, microphone or external action was requested for this check.

Owner check: leave Chrome connected. Start Gemini 4 Live with the mic button. Say “Delegate a task to check CPU and memory and summarize the readings.” Review the exact objective, approve once and listen for the result. Request a revision and deny it. Check Tasks for the declined task, then stop voice. Live microphone, Gemini delegation and speech playback remain owner checks. Use **Files → Review folder** on a disposable folder and review the exact scope. In main chat request a Calculator action and verify that it still needs a separate exact confirmation. Public web stays off while Chrome is connected.

## Combined desktop • 28 December 2026

[Source accounting and walkthrough](combined-desktop.md) for the local integration. Earlier entries below are source-specific records. Windows x64 MSVC, Rust 1.100.1, Node 24.14.1, locked offline dependencies, three Cargo jobs, debug symbols and incremental builds off. One shared target. Frontend built first.

| Final check | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Default Rust | 488 (483 unit + 5 integration) | 0 | 35 |
| Desktop Rust | 613 (608 unit + 5 integration) | 0 | 35 |
| Focused desktop, Chrome and takeover | 12 | 0 | 0 |
| Vitest | 199 in 16 files | 0 | 0 |
| Node paired session / Ratings | 12 / 5 | 0 | 0 |

Overlapping configurations and nested crash subprocess results are counted separately, never added to the top-level counts. Both all-target Clippy runs with warnings denied, Rust formatting, both locked builds, TypeScript, Vite and compiled GUI help passed. Existing directive and chunk-size warnings remain. No dependency changes.

The full Rust suites ran single-threaded in a byte-verified disposable source mirror outside the protected worktree path. Six default fixtures initially failed because their empty local target directory was missing. Only that directory was added. The desktop test for task replacement now asserts deferral on an empty desktop and availability after submission. Focused Rust, formatting, lint, builds, extension and frontend checks ran in the combined checkout. After the Rust mirror was made a presentation-only adjustment removed a duplicate Tasks orb and aligned Home. The final frontend tests, built UI review and native compilation include that adjustment. The staged 34,731,008-byte executable matched the desktop build by SHA-256. Its embedded asset names and Cargo dependency file matched the final App JS, entry point and CSS. The shared Cargo target measured 2,148,934,664 logical bytes including reused artifacts.

Independent review led to regressions for empty Chrome reads, revocation during a response and cancelling video preparation before IPC. The local preview cancel button is replaced by runtime cancellation once submission starts. The desktop approval identifies the correct scope, focuses Deny and restores focus. One streaming renderer handles the original jump-to-latest assertion. Task postconditions, authorization and target identity checks remain native.

Local samples, not authenticated benchmarks

- Isolated headless Edge with mock Tauri events and local assets at 1132 × 780 and Settings at 810 × 660. A short orb click focused Command. Fourteen characters arrived intact in 454 ms with 22 ms requested delay per character. One renderer counter sample was 57.5 fps during simulated thinking. No idle FPS or hardware GPU conclusion. Tasks displayed one orb and a Markdown table.
- Five synthetic silent 480 × 270 WebM drops of 10,286 bytes each, then Discard. Forced-GC JS heap was 3,950,704 bytes initially, 4,354,920 after the first discard and 4,951,516 after the fifth. Only the ready command reached mock IPC. This short sample includes warm-up and excludes native video buffers. Longer-run retention remains unmeasured.
- Twelve synthetic Windows input notifications took 94–218 µs from queue post to pump exit. The test process went from 320 to 322 handles after the series. Simulated stop to next dispatch rejection took 0.5–4.3 µs. These do not measure human input latency.
- Mocked paired Chrome took six turns, 29,724 serialized request bytes and 13 ms tool time including simulated approvals. No live token or latency claims.

Still pending owner acceptance on real devices and accounts. In particular, verify Chrome extension 1.1.0 on Aether, physical interruption in Calculator, real Gemini audio, actual provider responses, Calendar decisions, and chosen export destinations. No user prompts, microphone recordings, real approvals, media uploads or Google writes were used in the automated checks.

## Full recording and audio review · 27 December 2026

The experimental desktop can send the original recording to Gemini 3.8 Flash after explicit confirmation. The earlier three-frame ChatGPT mode remains separately selectable. Both are tool-free and neither grants permission to act on recorded instructions.

- The frontend suite passed 133 tests. TypeScript and Vite passed with existing motion directive and large lazy 3D chunk warnings. New tests exercise the UTF-8 packet and file limit, setup when the key is missing, prompt submission without consent, isolated frame sending and cancellation on a profile change.
- Playwright used isolated Edge, the app CSP and mock Tauri commands. A synthetic 40,165-byte WebM with Opus went through the picker. A 45,649-byte H.264 MP4 with AAC went through drag and drop. Each complete file matched its input byte for byte at the mock boundary. There was one call per confirmation and none before it. Checked the small 680 × 540 layout. No owner's recording or provider account was used.
- Rust tests verify raw input and window restrictions, complete inline base64 round trip, static 2 fps with audio, no interaction storage or tools, incomplete response rejection, cancellation and API key isolation with redirect refusal against loopback.
- Rust formatting, desktop all-target Clippy with warnings denied, the offline locked Windows build and GUI help passed. The serial desktop suite passed 592 unit tests and 5 integration tests with 0 failures and 35 ignored in the hash-checked disposable checkout.
- Pending live check: use a short disposable recording with a visible change and a spoken detail absent from the screen. Ask “What changed on screen, what did I say, and when?” Confirm the full Gemini action and check both answers. The automated checks do not verify key eligibility, quota or authenticated interpretation.

## Phase 15G · Experimental desktop media · 27 December 2026

- In `experiment/ui-skills`, Vitest passed 129 tests in 11 files. TypeScript and Vite passed with existing Framer Motion directive and lazy 3D chunk size warnings. Rust formatting, offline locked desktop Clippy across all targets with warnings denied, the Windows desktop build and `gui --help` passed. The offline serial desktop suite in a hash-checked disposable copy outside protected paths passed 592 tests (587 unit and 5 integration), 0 failed and 35 ignored.
- Playwright in isolated Edge used the built frontend with the app CSP and simulated desktop IPC. A local piston lesson produced PNG, WebM and three-stage JSON downloads. Cancel then record worked. Reopening the JSON reached the expected diagram command. Reattaching WebM produced three distinct previews. No request was sent until Send. Removing the middle sample left two timestamped JPEGs in the mock request. A synthetic H.264 MP4 produced three distinct previews and Discard cleared them with zero sends.
- In the rebuilt Windows app, Settings exposed the model opener. The offline piston example prepared a six-second WebM and offered Save. File downloads were exercised in isolated Edge. Native Windows save destination, saved file reopening and authenticated interpretation of selected video frames remain for owner acceptance.
- To repeat, open Settings → Visual lessons → 3D models → Slider-crank, advance to the last step, and select Export while playing. Save a clip and the model JSON. Reopen the JSON through Visual lessons. Drop the clip in the main chat, review and exclude one frame, then optionally ask which visible parts moved. Only sampled stills are shared on Send. No audio or continuous video analysis.

## GUI desktop control and physical takeover · 27 December 2026

Local experiment on `codex/gui-desktop-takeover` based on `eafca10`. Windows x64 MSVC, Rust 1.100.1, offline locked dependencies, one Rust test thread, incremental and development debuginfo disabled. One reusable target with three build jobs. Built the app from the feature checkout. Both routine suites used a hash-checked source copy outside protected `.codex` paths. The in-tree focused run rejected eight path-sensitive fixtures, including trusted folders and skill storage. No path exclusions or assertions were relaxed.

| Check | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Default Rust suite (465 unit and 5 integration) | 470 | 0 | 35 |
| Desktop Rust suite (539 unit and 5 integration) | 544 | 0 | 35 |
| Focused desktop, UI Automation, permission and cancellation filter | 135 | 0 | 2 |
| Takeover subset | 8 | 0 | 0 |
| Frontend (including four desktop control checks) | 85 | 0 | 0 |
| Chrome session / ratings | 8 / 5 | 0 | 0 |

These suites overlap. Formatting, both all-target Clippy configurations with warnings denied, default and desktop builds, TypeScript, Vite, and the executable's `gui --help` passed. Vite reported existing directive and bundle size warnings. Initial fixture failures included stale references and a missing rendered image during a period with no foreground window. After the desktop became available, the owned tests passed. An intermittent missing menu inspection also poisoned the shared fixture lock in three subsequent tests. Reproduction in the default build showed a timeout after verified expansion. Temporary stage timings in the disposable copy measured 2,035–2,239 ms for a raw password search and 2,147–2,210 ms for a separate control sweep with the native dropdown open, before the requested read. Replacing duplicate scans on reads alone exposed another timeout at scroll. Metadata now rejects sensitive labels inside its existing traversal. Commands screen the bounded visible tree for password controls and sensitive labels before review and each dispatch, independently of model-selected limits. They also check target ancestry and identity. Screenshots still require the independent raw password search before and after capture. Budgets and assertions were preserved.

**What was exercised.** Mocked model turns test the callable catalogue, isolation after routing and refusal to mix desktop and delegated work. The GUI integration test uses the actual Rust dialog, deserialized decision, application UI broker, disposable native window, two button invocations and final display readback. This fixture uses two direct tool calls (inspection and the button sequence) and zero model calls. Decisions and physical interruption are simulated. Tests cover rejection of bypasses, duplicate or mismatched decisions, held inputs, before-dispatch and in-flight interruption, registration loss, fresh scope after pause, denial, expiry, revocation, cancellation and retirement. The monitor registration test checks Windows registration and restoration. The pump test posts synthetic notifications to a private thread queue. Neither injects keystrokes or moves the pointer.

**Measurements.** Run `cargo test --locked --features desktop takeover -- --test-threads=1 --nocapture` with `JARVIS_BENCHMARK=1`. From 12 synthetic iterations, stop entry to latched was 0.4–1.8 µs, to refusal of a new dispatch 0.6–2.2 µs, and to join of a deliberately blocked thread released by the test 41.6–103.8 µs. Posting a synthetic input notification to pump exit took 312–745 µs over 12 samples. The latter includes scheduling and teardown. None measures real input delivery or a blocking COM call.

In three pairs of 500 ms idle intervals the isolated test process recorded no CPU time increment at the Windows counter resolution. Working set went from 36,855,808 to 36,872,192 bytes (+16 KiB per pair), with one additional pump thread and 327 to 332 handles while armed. In the subsequent 12-cycle synthetic notification run, handles went from 327 to 332 on first arm, then 334 while armed and 329 after final teardown. No detector threads remained. The two additional process handles were not attributed. This short run does not establish long-term resource behavior.

**Pending owner checks.** Follow [desktop control and takeover](guidance.md#desktop-control-and-takeover). Test mouse movement, buttons, wheel and keyboard separately, including immediately after approval. Check that cancellation preserves any already verified step. Live GUI Calculator model rounds, tool calls, latency, hardware input timing and behavior on the owner's applications remain unmeasured. Earlier CLI acceptance is separate. No authenticated inference, real account changes, input injection or live desktop-control workflow was used for automated verification.

## App-wide cinematic polish · experimental Windows build

Expressive orb follow-up. The 9 focused canvas and SVG tests passed. The full frontend suite passed 175 tests across 15 files, 0 failed and 0 skipped. TypeScript, Vite, Rust formatting and the locked offline desktop build passed. A synthetic browser fixture checked the rendered gaze, press and smile. At 1180×770 and 710×585, all 12 clicks varied the route, stayed inside the workspace, focused the prompt and met its outline with a maximum measured gap of 0 CSS pixels. Reduced motion skipped the trail. No Rust changes or live inference for this refinement.

Shortcut feedback follow-up on the same experiment. The desktop frontend passed 173 tests across 15 files, 0 failed and 0 skipped. TypeScript, Vite, Rust formatting and the locked offline Windows desktop build passed. An isolated Chrome fixture checked mouse press and release, fast disclosure toggles, physical key event highlighting and reduced motion. The first visual check caught an unreadable pressed label. The corrected press uses an accent label on a darker fill. No change to native registration. The new executable launched and responded. Full Rust results below cover the preceding build.

Formatting, locked all-target Clippy with warnings denied and Windows builds passed for default and desktop. The desktop executable in `target/polish` is 34,520,576 bytes. The shared Cargo target measured 2,042.6 MiB, separate from the 68.7 MiB worktree target including the retained prior preview. Checked the executable against its `gui --help` and opened it with all nine supported capability flags. Native Home rendered, Ctrl+Alt+Space opened Quick Ask and Escape closed it. Public web stayed off. Chrome did not reconnect automatically. Fresh extension pairing and authenticated acceptance remain owner steps.

Continues the uncommitted orb work on `experiment/cinematic-orb` from 6f3f784. The other experiments and main are outside this build. Added no new dependency, provider or permission.

- Windows 26300 x64 MSVC, Rust 1.100.1, Intel Core i5-13420H, Intel UHD, 16 GB. Shared Cargo target, no incremental build or debug symbols. Single-thread default suite 486 passed, 0 failed, 35 ignored. Desktop suite 593 passed, 0 failed, 35 ignored. Both used hashed disposable source copies outside the protected .codex path. Live tests remained excluded. 20 focused desktop shell, orb, guidance and duplicate-import tests also passed directly in the experimental checkout.
- Frontend 172 passed, 0 failed across 15 files, including the preview drop guard, no delayed celebration after minimizing, incomplete outcomes, matching decision receipts, identity retention, table scrolling, attachment capacity, Quick Ask, diagrams, keyboard, clocks and teardown. TypeScript and Vite passed with existing dependency directive and large bundle warnings. Extension checks 8 session and 5 ratings passed. The first integration run exposed display preferences missing on first launch and two red scroll tests during parallel work. Restored initialization, cleared withdrawn drafts and reset profile-specific positions. Subsequent runs preserved the original assertions.
- A review reproduced a real image read on a preview drop and a stale completion animation on restore. Both regressions now pass. An opaque preview backdrop masks Settings. The gallery produced only the initial mocked ready handshake. No real microphone, account, authentication, external actions or approvals were used for automated testing.
- Before and after, same offline production-asset fixture with mock Tauri, headless Chrome 159 on Windows at 1280×800, DPR 1. One 4.2-second sample per state, after 350 ms settling. Timed browser animation frames and renderer Performance.TaskDuration with the same harness. The stream received 80 synthetic Markdown deltas at 50 ms spacing. JS heap is a point sample. Neither WebView2 process CPU nor GPU utilization is measured.

| Sample | Mean frames/s | Median / p95 frame gap (ms) | Main-thread busy | JS heap (MiB) |
| --- | --- | --- | --- | --- |
| Home before | 60.1 | 16.7 / 16.9 | 7.18% | 5.7 |
| Home after | 60.1 | 16.7 / 16.9 | 11.21% | 5.5 |
| Streaming before | 60.1 | 16.7 / 16.8 | 20.84% | 14.4 |
| Streaming after | 60.2 | 16.7 / 16.8 | 18.90% | 11.0 |

Idle activity was higher in this short run. Blink timing and system load vary. These single samples cannot establish a throughput or memory improvement. After a scroll to the top, the next chunk previously set scrollTop to 2517 px. It now remained 0 and offered Jump to latest. The jump ended with a zero-pixel bottom gap. At 1100×730 the Tasks icon stayed at (22, 119.39) on rail expansion. Hover preview selected theme 1 while storage stayed at 0, then reverted. Reduced motion produced zero focus laps. The overlaid rail still temporarily covers part of the small task orb on expansion.

Checked rendered offline fixtures at 1280×800 and 1100×730, plus 1100×705 and 710×585 at simulated 150% device scale. No horizontal gallery overflow in the narrow test. Final TypeScript and Vite build passed. Formatting and both locked all-target Clippy runs passed with warnings denied. Default Windows build passed. Desktop tests used the first production bundle with the same Rust sources. The final build uses the later preview, persistence and capacity fixes. Checked all 159 tracked Rust and Cargo input files against the desktop test copy. Native voice, real guidance over external applications, focus restoration across monitors, fresh pairing and Google operations need separate owner acceptance.

## Cinematic glass orb · local experiment · 27 December 2026

Isolated from `6f3f784` on `experiment/cinematic-orb`. Compared a local contact sheet of the supplied recording with the synthetic interface. Original glass and white face, three themes, compact surfaces and real broker remain. No new dependencies. Windows 26300, x64 MSVC, Rust 1.100.1, i5-13420H, Intel UHD, 16 GB. Shared Cargo target, debug symbols and incremental compilation off. Do not stage over the installed app.

- Frontend 140 passed across 12 files. TypeScript and Vite pass with the existing vendor directive and large chunk warnings. Extension fixtures 13 passed. Formatting, locked offline all-target Clippy with warnings denied and builds passed with default and desktop features. Desktop assets built first.
- Single-thread Rust suite in a disposable source copy outside protected .codex paths, same Cargo target. Default 486 passed, 0 failed, 35 ignored. Desktop 593 passed, 0 failed, 35 ignored. Focused desktop shell, orb and voice 57 passed, 2 ignored. First desktop run had 18 failures in fixture and automation tests. Focused rerun (29 passed, 1 ignored) and full rerun passed without changing assertions or source. Initial cause unconfirmed.
- Tests include main-window ownership, stale starts, cancellation, bounded audio levels, and two successive polls on release. The latter reproduced a bug where a finished utterance could be cancelled before the phase changed. Also covered click vs hold, keyboard, focus loss, missing configuration, approval, first chunk, reduced motion, preview isolation, geometry, visibility and teardown.
- Network-blocked browser with synthetic Tauri events, no accounts or microphone. Checked normal 1280×800, narrow 710×630, short 950×550 and 745×605 at 1.5×. Paused the production pulse at 255 and 712 ms. Explicit numeric SVG end offsets fixed Chromium holding the highlight at the start. The trail and outline advanced in separate phases. Verify native WebView timing and real Gemini audio separately.

Synthetic canvas profile, one pass per revision in headless Chrome 159.0.8154.113. Mounted a 300 px glass orb in a 1280×800 viewport at DPR 1 with quiet enabled. After 630 ms warmup, counted canvas clears for 11.5 s idle and 3.3 s per active state. Moved a synthetic pointer around the face on each browser frame. Supplied a constant 0.38 test level in voice states. Busy time uses the delta of the renderer Performance.TaskDuration counter divided by wall time. This includes the test driver. Heap is a point sample subject to garbage collection.

| State | Paints/s before → after | Median / p95 paint gap in ms before → after | Renderer main thread busy before → after | JS heap MiB before → after |
| --- | --- | --- | --- | --- |
| Quiet idle | 0 → 7.5 | asleep → 50 / 51 | 1.00% → 1.72% | 5.9 → 6.1 |
| Hover | 24.2 → 60.0 | 41 / 51 → 17 / 17 | 2.59% → 4.45% | 6.1 → 4.5 |
| Thinking | 36.2 → 32.9 | 33 / 34 → 33 / 44 | 2.29% → 2.52% | 6.5 → 4.4 |
| Listening | 48.4 → 26.0 | 17 / 34 → 34 / 53 | 2.93% → 2.70% | 6.7 → 4.1 |
| Speaking | 41.7 → 27.0 | 17 / 34 → 33 / 50 | 3.20% → 3.04% | 6.9 → 4.3 |

Idle includes sleeping between breath and blink bursts. The new renderer spends more time following the pointer and updates settled voice states less frequently. Timing varied across runs. These figures do not measure native WebView2 FPS, whole-process memory, GPU load or microphone latency. Five production-asset Home → Settings → Preview orb → Home cycles left one glass canvas, no outstanding pulse and no extra assistant commands. An early simulated release followed by a second deliberate hold produced one start and one finish.

Owner check: select Settings → Appearance → Preview orb, try Thinking, Listening and Prompt pulse, then Done. On Home verify immediate focus by clicking and typing without submitting. To test Gemini separately, leave paired Chrome mode, check Gemini setup and hold until listening. Release to finish or use Escape to interrupt. No live microphone, inference, account data or real approvals were used for fixture tests.

## Isolated optimization experiment · 27 December 2026

### Scope and review

The reference is the desktop work in `codex/screen-control` at `eafca10c3bc0b713bc0792b68793bf481b8e454d`, including its 72 edited tracked files (5,848 insertions and 727 deletions), 21 eligible untracked files and local progress record. Main at that commit alone lacks the recent Quick Ask routing, Chrome coexistence, Windows guidance and control, procedures, schedules and protected Exa setup. The source and disposable validation copy matched all 273 selected inputs, including documentation and templates. The SHA-256 of the local manifest of names, hashes and local-change markers was `D53481310987299F5BB00DD4D324744D9ACFC51E1947EE35D13EDDF9C27A675A`. No credentials, provider profiles, live WebView data or user captures entered the snapshot.

The benchmark used a local snapshot on `experiment/optimization`. The publication candidate includes the reviewed desktop source from that snapshot and the optimization changes. The local progress journal, generated assets, Cargo cache and preview executables stay outside Git. The implementation delta from the snapshot spans the following files.

| Priority | Evidence, decision and boundary | Files |
|---|---|---|
| 1 | Reproduced late attachment and automatic timetable dispatch after a profile switch. A generation check now drops stale reads and errors. A long UTF-8 draft that passed the character limit could clear the composer and leave Cancel stuck. Check the 16 KiB bound before changing state. Stable per-message keys keep surviving Markdown nodes through rollover, including identical answers. | `desktop/src/App.tsx`, `App.test.tsx` |
| 1 | The main WebView reported visible and continued eight CSS animations while Windows reported a zero-sized surface. The scoped native resize event now temporarily applies reduced motion. Positive dimensions restore the selected preference. | Same two files |
| 1 | Delayed and replayed task snapshots could join a Quick Ask or repeat its completion. Capture the previous task before enqueue, qualify new task IDs locally and close delivery after the first terminal event. Continue sending known in-flight updates after foreground completion. The native-only marker stays out of JSON. Existing per-window subscriptions preserve legitimate repeated replies. Profile changes reset the feed. Approvals stay in the workspace. | `src/desktop.rs`, `src/desktop/shell.rs` |
| 1 | A verified forget operation cleared the history store but sent its old copy in the next model request. Discard the prior history and recalled packet on forget or correction, retaining required current-turn messages. Snapshot whole-turn sizes so later receipts cannot invalidate trim accounting. Skip cloning older turns that cannot fit a plain request. Keep packet removal order and the final serialized size check. Omit callable schemas after round or tool budget exhaustion. | `src/conversation.rs` |
| 2 | One writer call per SSE delta could multiply GUI events. Process frames from a single received chunk in order and flush their valid text together, even if a later frame fails. Single frames go directly to the writer. No additional wait, new model call or cross-request cache. | `src/chatgpt/stream.rs` |
| 2 | Native search opened files with incompatible names and extensions. Reject path-only file nonmatches after existing exclusions, still traverse eligible folders and fully revalidate candidates. Native search coverage now reports `filtered_files` separately from verified files, skipped records and stop reasons. Full inventory, pinned handles, hard links and index verification retain their checks. | `src/agent/storage.rs`, `src/agent/storage/tests.rs` |
| 2 | The hidden shortcut loaded the full workspace and teaching tools. Split entry points by window. A failed import now has a local Retry screen and an explicit Quit action for main. Finished strokes reuse immutable geometry. For animated models, fit the existing motion envelope without calculating a vertex fit that would be overwritten. The heavy 3D scene was already lazy. | `desktop/src/main.tsx`, `main.test.tsx`, `Ink.tsx`, `ModelScene.tsx` |
| 3 | The bounded UI Automation helper slept for up to another 12 ms after process exit. Wait on the owned child handle, checking the same cancellation and deadline at most 12 ms apart while waiting. The kill-on-close job and pipe checks remain in place. | `src/agent/application_ui/helper.rs` |

Three read-only audits covered the runtime, frontend and integrations. Independent review found no blocking regression and flagged the failed-import path. A synthetic module failure reproduced the blank screen before the fallback was added.

### Method and results

Windows build 26300, Core i5-13420H, Intel UHD, 15.67 GiB visible RAM, x64 MSVC, stable Rust 1.100.1, Node 24.14.1, npm 11.11.0. Both builds use the same locked dependencies, offline Cargo dev profile with debug symbols and incremental compilation off, two build jobs, `desktop` feature and production TypeScript/Vite assets. A single disposable Cargo cache outside protected paths served both builds. Verification used serial Rust tests, disposable fixtures, scripted providers and no live sign-in, voice recording, personal browser, email or calendar. Sol Medium remains the native default. Tables show medians (minimum–maximum), optimized minus baseline, and relative change. CPU differences are in percentage points before the relative column. Ranges describe these runs only.

### Window and UI measurements

| Measurement | Baseline | Optimized | Difference | Relative | n each |
|---|---:|---:|---:|---:|---:|
| Main JS, bytes | 779504 | 763432 | -16072 | -2.06% | 1 |
| Quick Ask JS, bytes | 779504 | 595539 | -183965 | -23.6% | 1 |
| Two views JS sum, bytes | 1559008 | 1358971 | -200037 | -12.83% | 1 |
| Total JS, bytes | 1318064 | 1320770 | +2706 | +0.21% | 1 |
| Executable, bytes | 34398720 | 34435584 | +36864 | +0.11% | 1 |
| CLI help, ms | 35.29 (32.78–48.35) | 35.89 (32.33–54.23) | +0.6 | +1.7% | 16 |
| Hidden Quick Ask ready, ms | 639.5 (589–719) | 637 (608–1249) | -2.5 | -0.39% | 6 |
| Main ready, ms | 651 (604–732) | 657 (629–1354) | +6 | +0.92% | 6 |
| Animation frames in 3.9 s | 234 (234–235) | 234 (229–234) | 0 | 0% | 6 |
| Visible CPU, % of one core | 46.22 (35.26–49.3) | 46.88 (37.48–55.18) | +0.66 | +1.43% | 6 |
| Visible working set, MiB | 535.61 (533.16–538.94) | 534.98 (533.55–545.36) | -0.63 | -0.12% | 6 |
| Visible private bytes, MiB | 271.11 (270.41–277.99) | 272.69 (270.36–282.91) | +1.58 | +0.58% | 6 |
| Visible handles | 3843.5 (3836–3852) | 3852.5 (3841–3874) | +9 | +0.23% | 6 |
| Visible threads | 187 (186–189) | 187.5 (186–196) | +0.5 | +0.27% | 6 |
| Minimized CPU, % of one core | 28.96 (24.3–34.24) | 0 | -28.96 | -100% | 6 |
| Minimized working set, MiB | 543.11 (540.98–546.8) | 545.96 (541.98–553.77) | +2.85 | +0.52% | 6 |
| Minimized private bytes, MiB | 277.82 (277.33–285.02) | 281.4 (277.95–290.2) | +3.58 | +1.29% | 6 |
| Minimized handles | 3847.5 (3841–3855) | 3853 (3839–3872) | +5.5 | +0.14% | 6 |
| Minimized threads | 188.5 (187–191) | 189.5 (188–197) | +1 | +0.53% | 6 |
| Four Settings and Home cycles, ms | 57.78 (50.52–131.68) | 53.24 (42.82–86.64) | -4.54 | -7.86% | 8 |
| 32 draft changes, ms | 57.72 (42.83–179.26) | 49.46 (45.05–218.46) | -8.26 | -14.31% | 8 |
| One history rollover, ms | 24.48 (17.49–43.06) | 6.85 (4.19–16.71) | -17.63 | -72.02% | 8 |
| 32 streaming Markdown updates, ms | 125.97 (112.62–227.29) | 121.71 (107.5–426.73) | -4.26 | -3.38% | 8 |

- The asset figures sum uncompressed JavaScript from the static imports for each window including the motion preload. Main also includes its selected dynamic entry and transitively loaded modules. The two-view sum counts shared modules in both renderer graphs. These are source bytes, with no assumption about disk cache, network transfer or private memory. Vite still warns about the optional 538.63 kB ModelScene chunk. No dependencies changed.
- CLI measurements timed process launch through successful `gui --help` exit including PowerShell capture, 16 alternating pairs after one warm-up pair. Desktop timings used matching temporary Tauri hosts embedding each production bundle with a separate test WebView2 data folder. The hosts emitted synthetic ready events and had no model, account, real shortcut registration or browser connection. Main readiness means the React setup effect reached the probe after the Rust mock replied. Quick ready means the hidden window registered its listeners. These exclude real provider and shortcut latency.
- The first desktop pair measured 1,788 and 4,465 ms process-to-ready. This single first-use pair includes executable and WebView warm-up effects. There was no cache flush or controlled cold boot. The slower first experimental launch and one 1,354 ms warm outlier need a larger startup study. Six subsequent alternating pairs used the same 1,130 × 750 logical main window and hidden Quick Ask, first visible and then minimized. Visible animation-frame callbacks over 3.9 seconds give a median 60 Hz for each. This is a scheduler sample, not a per-effect render rate.
- Every sample included the test host and seven WebView2 descendants. PowerShell sampled process CPU time over 1.8 s in each state and summed working sets, private bytes, handles and threads. Working sets double-count shared pages. Private bytes measure commit. Zero CPU means no measurable CPU-time increment in these short samples. It does not imply zero background cost. A separate visibility probe saw `document.hidden` remain false and the running CSS animation count go from 8 to 0 while minimized. Visible CPU, working set and readiness medians were similar. There is no established RAM reduction. The minimized private-byte median increased by 3.58 MiB.
- Temporary Vitest/jsdom fixtures alternated the original and updated App in one test run, one warm-up plus eight measured pairs. All 18 fixture cases passed. They timed four Settings/Home cycles, 32 input changes, a message and reply rolling a full 24-row history, then 32 individually delivered Markdown deltas. Retention of the first surviving DOM node changed from 0/8 to 8/8. Listener count grew from five to six while mounted for the native resize signal and returned to zero after every unmount. The rollover improvement was consistent. Typing and streaming had large outliers. These tests time React and DOM work with mocked IPC and canvas, excluding actual presentation latency. The Windows hosts were closed between runs. No dedicated GPU, per-effect frame-time, memory-growth soak, physical shortcut-to-focus or mixed-monitor measurements were taken.

### Native and inference comparisons

One warm-up pair and six measured pairs alternated order with `JARVIS_BENCHMARK=1`. Original and changed Rust test runners used the same synthetic inputs and profile. The baseline runner added instrumentation and the new regression assertions, including a mechanical extraction of its original per-frame loop. Three new assertions deliberately fail there after producing counts and times. This comparison is distinct from the untouched baseline suites. For the request profile each sample is the median of 21 iterations. Queue and local broker include three observations per run. Short timings on a shared laptop are noisy. There is no provider latency or human approval wait in these numbers.

| Measurement | Baseline | Optimized | Difference | Relative | n each |
|---|---:|---:|---:|---:|---:|
| Native search, µs | 74035.5 (51929–76878) | 11500 (9351–15530) | -62535.5 | -84.47% | 6 |
| Mock index path, µs | 1415.5 (1206–3215) | 1835 (1371–4048) | +419.5 | +29.64% | 6 |
| Stream writes | 1024 | 32 | -992 | -96.88% | 6 |
| Stream fixture, µs | 4217.5 (3302–8440) | 4909 (3636–10150) | +691.5 | +16.4% | 6 |
| Final report, bytes | 6648 | 3419 | -3229 | -48.57% | 6 |
| Empty history, µs | 859.5 (666–1235) | 998.5 (755–1329) | +139 | +16.17% | 6 |
| 16 turns before trimming, µs | 2558.5 (2155–3175) | 2068 (1568–2642) | -490.5 | -19.17% | 6 |
| Inventory of 256 files, µs | 19205.5 (12292–21205) | 18281.5 (13495–25936) | -924 | -4.81% | 6 |
| Inventory of 2,048 files, µs | 132108 (99880–180876) | 126870.5 (98545–161937) | -5237.5 | -3.96% | 6 |
| Local broker, µs | 5 (4–17) | 6 (3–17) | +1 | +20% | 18 |
| Queue, µs | 40 (30–363) | 56.5 (24–233) | +16.5 | +41.25% | 18 |
| 1,000 summaries, µs | 246 (158–503) | 203.5 (162–452) | -42.5 | -17.28% | 6 |
| 100 serializations, µs | 2230.5 (1943–4405) | 2560 (1853–2712) | +329.5 | +14.77% | 6 |
| Protected save, µs | 3272.5 (2322–11989) | 3176.5 (2141–25232) | -96 | -2.93% | 6 |
| Folder recovery, ms | 27.5 (21–45) | 26 (21–56) | -1.5 | -5.45% | 6 |
| 40 commits, median µs | 2796.5 (2382–3578) | 3367 (2450–3800) | +570.5 | +20.4% | 6 |
| 40 commits, p95 µs | 3911 (3253–26561) | 4505.5 (3361–9083) | +594.5 | +15.2% | 6 |
| Owned accessibility test, ms | 278.43 (243.35–341.09) | 304.8 (276.88–413.29) | +26.37 | +9.47% | 6 |

- The native fallback reduced full file verification from 1,026 files to one in a synthetic folder containing 1,024 irrelevant binaries, a second PDF and a nested matching PDF. Both paths returned the same 5-byte match. The mock index path supplies a verified candidate without launching Everything. No live index-speed or drive-wide projection follows. Full inventory still visits and validates eligible files.
- The two-response task list fixture used one tool call, identical initial 7,209-byte requests and a final call containing the verified output. The new guard covers either budget being exhausted. One-response ordinary chat still measured 7,203 bytes empty and 11,349 with the 16-turn fixture, retaining the same recent turns under a 12,288-byte cap. The early suffix check applies to plain requests without optional notebook, memory or skill catalogues. No authenticated tokens, cache hits, time to first token or network savings were measured.
- The SSE workload contained 1,024 UTF-8 deltas across 32 reads. It measures writes to a counting buffer, including decoding and frame construction. Buffering costs some local work. There is no delay across reads. Smaller write counts can reduce window events when the transport batches deltas. They do not predict the number of deltas in a real network read.
- The owned UIA helper timing includes the test process, fixture startup, helper and readback. Exit signals eliminate the unconditional sleep after an early exit. This sample did not demonstrate a faster end-to-end probe. The hung-helper fixture still checks bounded timeout, cancellation, reaping and reuse.
- The aggregate was 696 JSON bytes and 1,134 protected bytes in the folder fixture. The restored inventory remained historical, required current approval and was reused. The mock public research fixture measured 11,079 repeated versus 10,311 referenced bytes in both builds. Mock Gmail revision retained two prompts, two GETs and one PUT with schema bytes of 11,429 before and 5,109 after the write. The Chrome targeted read fixture reused observations while retaining live controls. These were existing behaviors.
- The empty-history fixture, mock index, helper, queue and some serialization and commit medians increased. The ranges overlap. No speed gain is established for those paths. The selective file search and counts of writes and unusable schema bytes are the clearest repeatable changes.

For the Rust samples the focused filters were `native_filter`, `batch_stream`, `final_reporting`, `core_request_profile`, `bounded_inventory_profile`, `folder_checkpoint_restores_only_aggregates`, `checkpoint_fixture_commit_latency`, `helper_returns_structured_owned_tree`, `chrome_targeted_read`, `search_verifies_mock_index`, `ordinary_web_research_replays_evidence` and `google_conversational_draft_revision`. Run the selected binary tests serially with `--nocapture` in the isolated fixture environment. Application diagnostics remain opt-in.

### Audit decisions and limits

Keep one worker, typed plan validation, current broker state and action-specific approvals. No new cache, dependency, task service, credential handling, shortcut registration or polling loop was needed. The single worker, exact approvals, cancellation and retirement, checkpoint recovery, account binding, Chrome reconnect checks, direct URL reads without a search key, Exa protection and scoped command routing remain covered by tests. There is no change to model defaults, provider selection, live retry policy or protected directories.

Deferred work includes isolating GPU cost and per-frame paints on mixed DPI, provider catalogue requests across cold sessions, cancellation latency of blocking transports and measuring the cost of repeated durable-stop checks before changing any security-critical read cadence. The review also covered Gemini voice and dictation, schedules, skills and procedure execution, notebooks, file plans, Windows guidance, Google and timetable, Chrome and Public web. No live account tests, actual audio-device latency or unattended automation were run. Scripted verification cannot establish authenticated reliability or long-term leak freedom.

### Verification and reproducibility

| Check | Baseline | Optimized |
|---|---|---|
| Default Rust | 478 unit + 5 integration = 483 passed | 481 unit + 5 integration = 486 passed |
| Desktop Rust | 582 unit + 5 integration = 587 passed | 585 unit + 5 integration = 590 passed |
| Ignored and failed per Rust configuration | 27 unit + 8 integration ignored, 0 failed | 27 unit + 8 integration ignored, 0 failed |
| Frontend | 112 passed in 9 files | 118 passed in 10 files |
| Chrome extension and ratings | 13 passed | 13 passed |
| Formatting, all-target Clippy with warnings denied, both MSVC builds, GUI and assistant help, TypeScript and Vite | Passed | Passed |

The final focused security, recovery, voice, Quick Ask and integration selection passed 42 with 1 ignored and 0 failures. Counts overlap across configurations. Nested child-process results are counted through the parent test only. The initial failures were new red tests demonstrating the issues above. The unmodified reference suites passed. The focused interim Rust rerun passed all nine selected checks, including a blocked helper timeout and cancellation, profile-independent memory deletion, request trimming, Quick Ask delivery, aggregation, streaming and filtering. No ignored or authenticated test was enabled.

Reproduce from a source copy outside protected paths with the correct frontend assets. Use `npm ci --offline --no-audit --no-fund`, `npm run test` and `npm run build` under `desktop`, plus `node --test tests/chrome-session.cjs tests/chrome-ratings.cjs` at the root. Use `cargo fmt --all -- --check` and the following for both default and desktop configurations, adding `--features desktop` before any double dash for the latter. Set `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_INCREMENTAL=0`, `CARGO_BUILD_JOBS=2`, and `RUST_TEST_THREADS=1`. Reuse one isolated target directory at the disposable source root. Run `cargo clippy --locked --offline --all-targets -- -D warnings`, `cargo test --locked --offline -- --test-threads=1` and `cargo build --locked --offline`. Do not stage to desktop-live.

### Pre-publication review · 27 December 2026

The 273-file candidate includes 99 changes from the base commit. Checks covered credential patterns, account and path identifiers, unexpected binaries, ignored runtime state and selected authorization paths. The identity token belongs to a synthetic test and both extension manifests contain public keys. No live credentials were identified. Pattern checks and focused review cannot prove absence of all secrets or flaws.

The lockfile-only npm audit returned zero reported vulnerabilities. All 414 registry entries in Cargo.lock matched the locally cached registry checksums. A local TOML and Rust semver comparison with [RustSec revision 3efcfee](https://github.com/RustSec/advisory-db/tree/3efcfee55d810116c8a14adfd04077b56cf006b0) checked 1,673 crate records, excluded withdrawn advisories and found no affected versions among 74 matching package/advisory pairs. This was a range comparison, not a full cargo-audit run.

Crates.io marked `serde`, `serde_core` and `serde_derive` 1.0.229 as yanked without a reason in the registry response. [Cargo retains locked versions](https://doc.rust-lang.org/cargo/commands/cargo-yank.html). Keep the verified lockfile for this comparison and evaluate a non-yanked version with both Windows suites before promoting the experiment.

### Preview and acceptance

These are local Windows development executables under `%USERPROFILE%\.codex\worktrees\optimization\jarvis`. Keep the uncommitted worktree intact.

| Path under the worktree | SHA-256 |
|---|---|
| `target\baseline\jarvis.exe` | `56EED87414D0DF0C5CCB7BB481174E6F2D718A128C7C1EA050A3E125E4EFAC34` |
| `target\optimized\jarvis.exe` | `E43325993CC2848624F2467B966D5821E5D61BB2D50E912FBFFA009DCB94B763` |

The everyday GUI and a Chrome native host were running. Resume is bound to the registered executable path. Switching would disconnect that session, so it was left running. When finished with it, use Exit → Quit, wait for shutdown, then run the following from PowerShell. Use one preview at a time. A preview shares the normal app identity and can read your usual configuration. Keep preferences unchanged. The web flag offers Public web through Tools with separate approvals. A paired Chrome session and Public web are mutually exclusive. Leave Chrome disconnected for this comparison. Connect Chrome can re-register the host and replace the existing reconnect record.

```powershell
$root = Join-Path $env:USERPROFILE '.codex\worktrees\optimization\jarvis'
$build = 'optimized'  # or 'baseline'
$exe = Join-Path $root "target\$build\jarvis.exe"
if (Get-Process -Name jarvis -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 }) {
    throw 'Quit the current J.A.R.V.I.S. from its Exit dialog first.'
}
& $exe gui --allow-system-details --allow-folder-metadata --allow-ui-inspection --allow-window-vision --allow-ui-control --allow-google --allow-google-writes --allow-web --allow-productivity
```

1. Compare Home and Settings. Hover over the ASCII field, click twice, type a draft, minimize for 15 seconds, then restore. Check the original theme, orb, prompt animation and draft. Optional Task Manager readings should include the WebView2 children.
2. With a configured provider, press **Ctrl+Alt+Space** or your custom Quick Ask shortcut. Ask “Explain evaporation in two bullet points.” Check that one reply streams and finishes once in each view. Repeat deliberately to verify a second answer is retained. **Esc** hides Quick Ask.
3. Ask “Check my laptop's memory and storage, then summarize the readings.” Check the task and its final receipt. For the permission test ask “Summarize the folder C:\jarvis-phase13e-test using metadata only” only if the disposable folder exists. Deny a new prompt. No scan should proceed on a denial. Use a disposable fixture with distinct file extensions to compare filtered search. Do not authorize personal data for the comparison.
4. Open a built-in 3D lesson and rotate it. With a blank non-sensitive window active, press **Ctrl+Alt+D** or the configured shortcut, draw several strokes, undo and dismiss. Avoid capture or transmission. Quit the preview before using the other build or reopening the everyday installation.

Live provider quality, real browser sessions, user-specific shortcut timing and hardware voice remain owner checks. Benchmarking left the everyday executable, registration and saved preferences unchanged.

## Windows control experiment

Local checkout `codex/screen-control`, based on `eafca10`. Windows build 26300, Rust 1.100.1 x86_64-pc-windows-msvc and Node 24.14.1. Reused the existing Cargo target with incremental compilation and dev debug info disabled. The final checks used a disposable source directory outside protected Codex paths. Hashes matched all 260 tracked or eligible new files and 10 Vite outputs before testing. Later documentation edits do not affect the executable.

- `cargo fmt --all -- --check`, locked offline all-target Clippy with warnings denied, tests on a single test thread and build, both default and with `--features desktop`. **479 passed, 0 failed, 35 ignored** by default (474 unit and 5 integration). **555 passed, 0 failed, 35 ignored** with desktop (550 unit and 5 integration). These suites overlap. The compiled GUI help lists all seven opt-ins.
- **56 passed, 1 ignored in the focused desktop run**. Checks include owned Windows UIA, helper termination and cancellation, scope and launch gates, mocked guide transitions, voice and the paired browser. **5 targeted cases** include the earlier three failures and a changed edit and password field. These counts are subsets. A real expanded Win32 combo exposed the root and its desktop siblings. A broad provider lookup timed out and poisoned the shared Windows fixture lock for two later tests. Temporary structural tracing saw unexpected foreign node types and identifiers, without fetching labels or contents. The bounded check now verifies membership first and stops at the repeated root. The original navigation assertions and time limits are unchanged. The first desktop suite then stopped on a stack overflow in the folder broker integration. Pinning the large foreground future on the heap kept the same single-threaded execution loop and default stack size. The targeted test covered approval, denial, cancellation, revocation and shutdown.
- **92 frontend tests** across 8 files, TypeScript, production Vite and **13 Chrome extension tests** passed. Vite warned about bundle sizes. Tests include the local action handoff, cancellation while speaking, stale drafts, denied image transmission, existing Markdown, lessons and attachments.

### Measurements and limits

| Check | Earlier sample | Experimental sample |
| --- | ---: | ---: |
| Same seven-step mock Calculator plan | 638 bytes | 638 bytes |
| Local validation and state ticks | 1.7434 ms | 0.3703 ms |
| Serialized mock first request, routing off versus on in this build | 7,213 bytes | 7,960 bytes |
| Owned 31-node UIA observations, four reads | — | 81.3–95.7 ms |
| Owned two-button review preparation | — | 33.6 ms |
| Dispatch through final display check after local approval | — | 303.6 ms |

These are unoptimized samples. One run per configuration for the plan, one approved sequence, two identical enabled request sizes. The original plan timing came from the base checkout. The new test also checks progress. Scheduling and fixture differences preclude a speedup claim. The request-size comparison uses a single mock first turn in each routing configuration. Before the stack fix, a separate scripted desktop navigation and vision fixture sent 58,690 non-image request bytes. No live model traffic, cost estimate or inferred token savings. The Calculator test deliberately feeds wrong readings as well as the seven expected transitions. Its ticks consume no model calls. The UIA latency fixture uses an owned in-process target. A separate real child process created and inspected its own test window and exercised bounded IPC. A separate synthetic stalled helper was cancelled and reaped. Neither test measures the full latency of controlling another application.

Typical successful Quick Ask guidance requires a routing response followed by a guide response after permission. Requesting action review needs one more proposal. Verification is local. Dictation is an optional separate Gemini Live turn, with a 30-second recording limit, up to 12 seconds to finish and a 500 ms grace period for trailing text after completion. There is no provisional dispatch. No live provider, microphone, external Calculator, multi-monitor hardware or paired browsing acceptance is claimed. See [the walkthrough](guidance.md#try-this-build).

**Native launch check.** The desktop executable SHA-256 was `7FF5EF6B8379C12FAAF793C72426614B755CF81E6FC083EDC9BAF78D7170246A`. Only the experimental build was opened. Windows reported a main handle at 124 ms with 100 ms polling. This does not measure webview readiness. Settings showed **Ctrl+Alt+Space** and **Ctrl+Alt+Shift+D**. With J.A.R.V.I.S. itself in front, Quick Ask appeared in the window list at the first automation check 121 ms after initiating the shortcut. This includes automation overhead. The orb, prompt and Gemini button rendered. Dismissal returned to Settings. A single 5.033 s idle sample in Settings showed 55.8 MiB working set at both ends, no measurable CPU time increment, 27 threads and 422 handles for the host only. WebView2, GPU and provider costs are excluded. No microphone or model was used. Chrome needed fresh pairing.

## Combined Windows desktop

The 26 December 2026 integration combined Skills, Tools, Timetable to Calendar, Quick Ask, paired Chrome and guided learning on top of Liquid Glass. Both builds used the locked Rust dependencies with a single test thread. Formatting, all-target Clippy with warnings denied and both Windows builds passed. The default suite passed 470 (465 unit and 5 integration), with 0 failed and 35 ignored. The desktop suite passed 534 (529 unit and 5 integration), with 0 failed and 35 ignored. The suites overlap.

All 81 frontend tests and 13 Chrome extension tests passed. TypeScript, Vite and the compiled GUI help check passed. Vite warned about bundle size. The mocked checks cover switching profiles in Quick Ask and previewing a timetable while Chrome is paired. Disconnecting by itself does not trigger a Calendar write. The checks did not sign in, send screenshots or create real events.

## Guide and toolbar layout

- TypeScript and Vite passed with the existing bundle warnings. Frontend tests passed 74/74 and mocked Chrome session tests passed 8/8. In an isolated Edge preview with synthetic events, **Next** and **Send & draw** stayed visible at 395 × 156. The playback row also fit at 248 × 440.
- Windows desktop build, GUI help, formatting and all-target Clippy with warnings denied passed. The focused guidance and paired Chrome filter passed 22 with 1 ignored. The full Rust suite passed 520 (515 unit and 5 integration), 0 failed, 35 ignored. Checks used locked offline dependencies, one Rust test thread and a hash-checked copy outside the protected worktree.
- To check on your display, open Settings and check both shortcuts. With a non-sensitive window in front, open Desktop ink. Try **Select** for shapes, **Draw** for pens, then **Circle & explain**. Check the crop locally and discard it, or approve sending it to try a lesson. Drag the guide by its handle and check that the instruction, explanation and actions remain usable. Live explanations and approvals were not exercised by the automated preview.

## Control guidance with paired Chrome

- Reproduced the early Chrome rejection and stale Settings text before the fix. Tests check that paired control requests reach the window lease check, mismatched follow-ups fail, and each opening command gets its own disclosure. An owned Windows UI fixture and simulated Chrome pipe exercise separate approvals, revocation and connection survival. A mocked frontend click on Guide this app sends a whole-window inspection followed by a question without an image.
- Windows desktop feature, locked offline dependencies, single Rust test thread, disposable copy outside protected paths. Guidance and paired Chrome filter passed 22 with 1 ignored. Routine suite passed 520 (515 unit and 5 integration), 0 failed, 35 ignored. Formatting, all-target Clippy with warnings denied, build and GUI help passed. TypeScript and Vite passed with the existing bundle warnings. Frontend tests passed 71/71. Chrome session tests passed 8/8.
- Live owner check pending. With Chrome paired and idle, put Calculator in front. Use the drawing shortcut and select **Guide this app** before drawing. Check the window approval, then ask “Show me how to calculate 172 × 48. Wait for me to click.” Verify 8,256, close the guide and check Chrome is still connected. No authenticated model request is part of the automated check.

## Dragging the guide · Windows desktop

- The original header test saw one drag request from three gestures. The updated guide responds to the grip, title and blank header, and excludes the two action buttons. Synthetic Edge gestures on the production assets with a mock Tauri bridge covered the title and grip at 395 and 248 pixels wide, the visible orb and the separate side switch. These checks verify dispatch, not physical Windows motion.
- Rust tests exercise clear samples, a guide crossing the drawing, failed samples and a second window obstructing the same region. Capture and control checks still reject a guide hit. On Windows the desktop guidance and pairing filter passed 20 with 1 ignored. Full locked offline desktop suite passed 518 (513 unit and 5 integration), 0 failed, 35 ignored. Formatting, all-target Clippy with warnings denied, Windows build and GUI help passed. The disposable copy matched 239 checkout files and 10 production assets by hash. Frontend tests passed 70/70 and TypeScript and Vite passed with existing bundle warnings.
- Live check. During an explanation drag the title to an open area in the middle of the screen. Pass over the selection, uncover it, then try Next. Dragging the guide should leave the source window in place.

## Circle & explain playback · Windows desktop

- Reproduced the disabled Next button during a delayed check and missing worked lines with a mocked Tauri bridge. A held check accepts one navigation click only after success. A failed check drops it. Regression tests cover matching reasons, manual pacing, replay, reduced motion and opt-in playback. Rust checks the whole illustration before drawing, including the step, equation, reason and marks.
- TypeScript and Vite passed with the existing directive and chunk-size warnings. Frontend tests passed 69/69. In private headless Edge fixtures using the built assets, a simulated five-step trigonometry proof showed fractions and powers, delayed reasoning and steady Next through a held check at 395 and 248 pixels wide. No owner capture, image transmission or authenticated model call.
- Windows desktop feature with locked offline dependencies. Rust formatting, all-target Clippy with warnings denied, build and GUI help passed. Focused guidance and pairing filter passed 19 with 1 ignored. The first full run lacked a local target directory for six temporary-directory fixtures. After creating the directory, the automation filter passed 20 with 1 ignored. Full rerun passed 517 (512 unit and 5 integration), 0 failed, 35 ignored. The disposable test copy matched 239 repository files and 10 production assets by hash.
- Owner check. Circle a non-sensitive proof and approve the reviewed crop. Check that each transformation appears before the reason and that Next advances once. Verify the actual algebra independently. The renderer does not certify model-generated proofs.

## Automatic guide placement · Windows desktop

- A fixed corner based on the selection midpoint could overlap wide or centered crops. New placement tests cover all four sides, 125% and 150% scaling, a negative monitor origin, invalid coordinates and insufficient space. The frontend checks the physical rectangle sent for docking and stops before requesting a crop if no panel fits.
- 65 frontend tests passed. TypeScript and Vite passed. A local Edge fixture used a mock Tauri bridge to exercise review and playback at 248 × 440, 395 × 156 and 248 × 156 CSS pixels, as well as the normal panel. The denial fixture cleared the crop. These tests do not establish real desktop alignment.
- Windows desktop feature, offline locked dependencies, single test thread, shared Cargo cache, disposable copy of 239 source files and production assets verified by hash. Formatting, all-target Clippy with warnings denied and build passed. Guidance plus paired Chrome filter passed 18, desktop filter passed 49 with 2 ignored. Full routine run passed 516 (511 unit and 5 integration), 0 failed, 35 ignored. The preceding paired-guide build passed 514, 0 failed, 35 ignored and 8 simulated extension tests.
- For owner acceptance in a non-sensitive app, circle a wide area, confirm the guide leaves the rectangle clear and check the local preview. No authenticated image analysis or owner-window capture used in automated verification.

## Circle & explain · Windows desktop

- The production frontend passed 64 Vitest tests, TypeScript and Vite. In a local Edge fixture with a mocked Tauri bridge, a closed loop across a negative-origin screen produced one 335 × 270 crop request. The fixture exercised inspection, capture and transmission prompts, a denial that cleared the image, and page navigation with one mock image question. A 375 × 310 pointer viewport aligned the 335 × 270 SVG at (20, 20). A rendered arrow left the background transparent and ignored pointer input. The manual tools and attachment path passed the existing fixture too.
- Windows desktop feature, offline locked dependencies, a disposable copy of 239 files and production assets verified by hash outside the protected checkout. Formatting, all-target Clippy with warnings denied and the Windows build passed. Guidance tests passed 13/13, including a disposable Windows UIA fixture, crop bounds, stale observations and rejection of invalid drawing data. Desktop filter passed 46 with 2 ignored. Full routine run passed 512 (507 unit and 5 integration), 0 failed and 35 ignored. Filtered runs overlap the total.
- [Owner walkthrough](guidance.md) remains pending for authenticated image interpretation, accuracy over real content, local speech and alignment on physical displays. No real crop sent or live model call made during verification.

## Timetable to Calendar

The Windows checks used a synthetic screenshot, mocked native ChatGPT responses, a disposable Google credential fixture and the mock Calendar transport. No real events were created. A local Edge preview exercised the production frontend with a mocked desktop bridge. Live recognition, account consent and Calendar readback remain owner checks.

Windows MSVC debug build, Rust formatting, all-target desktop Clippy with warnings denied, TypeScript and Vite passed. Frontend tests passed 32/32. The focused Rust run passed 12/12. The serial desktop suite in a disposable source copy outside `.codex` reported **495 passed, 0 failed, 35 ignored** (490 unit and 5 integration tests passed). Ignored live tests stayed excluded.

The fixture checks account changes, denial, revocation, stale conflict checks, duplicate imports, partial writes, cancellation during dispatch, mismatched reminders and durable receipts. Frontend tests cover picker, drop isolation, cancellation, local preferences, uncertainty and invalidation after edits. The timing-sensitive cancellation test now pauses the mock transport at the second POST before triggering cancellation. No third POST is issued.

### Disposable calendar walkthrough

```powershell
# From the repository root after the desktop build
& .\target\debug\jarvis.exe gui --allow-google --allow-google-writes
```

1. Use an empty, disposable Google calendar you own. Copy its ID from Google Calendar settings under **Integrate calendar**. In J.A.R.V.I.S., sign in through **Tools** if needed. Under **Settings → Google Calendar**, use **Connect Google** or **Enable Calendar writes**. The existing flow requests Google reads and owned event writes. Only opt into session reads if you want ordinary chat to have that access too.
2. Make a screenshot of a synthetic weekly timetable with **Physics Lab**, **Tuesday 09:00–11:00**, **Room 204** and no private information. Drop it onto **Drop timetable**, or click that target to pick the file. Compare the extracted fields with the image. Correct any ambiguous values.
3. Set the disposable calendar ID, **Asia/Dubai**, **2027-01-04** through **2027-01-31**, weekly, and **30 minutes**. Choose **Check schedule**. Expect four meetings on January 5, 12, 19 and 26 with the first reminder at **08:30**. Excluding January 12 should reduce the total to three. Remove the exclusion and check again.
4. Choose **Review & save**, allow the read if requested, and deny the first batch. Check that the calendar is still empty. Repeat the review, verify the account, calendar and all four meetings, and approve once. Check the resulting series, room, private visibility and popup reminder in Google Calendar. No invitation should be sent.
5. Drop the same image again. **Check Calendar** should skip the existing class. A revised class may be proposed separately, but previous events stay intact. Use **Revoke access & cancel** in Settings to end the session grant. Remove the disposable events manually in Google Calendar when finished.

**Limits.** One image per review, up to 20 class rows, a maximum 180-day difference between term endpoints, supported Windows-backed IANA zones and up to 1,600 expanded events. Unknown times, invalid exclusions, incomplete coverage and ambiguous DST times require correction. Only owned calendars are supported. The app cannot infer holidays or safely update existing series. Calendar changes can race a remote insert even after a fresh check. A readback mismatch is uncertain, never automatically retried.

## Phase 14 desktop preview

### Generated 3D models

- Passed 48 frontend tests, TypeScript and Vite, cargo fmt, offline all-target desktop Clippy with warnings denied, Windows desktop build and GUI help. Generated geometry, rotation and bounds tests cover labelled primitives, profile revolutions, capped lofts, extrusions, tubes and triangle surfaces. Three.js and controls load in a separate chunk when the detailed view opens.
- Offline desktop tests from a disposable checkout passed 491 unit tests with 27 ignored. The first integration pass had 4 successes, 1 failure and 8 ignored. The existing system demo compared 0.908 with 0.9079999999999999 at tests/live.rs:131. Running the same integration binary against the final executable without edits passed all 5 routine checks with 8 ignored. No assertions changed.
- A mocked Responses turn passed custom glider coordinates to the desktop with one response and no worker action. Isolated Edge rendered a separate glider fixture and the four-stage jet, including zoom, rotation, part filtering and replacing the model at 510×440. The final camera change was exercised in the frontend suite and Edge after the Rust test copy was prepared. The Windows build includes that adjustment.
- The new native window was detected. Another app remained in front, so the native WebGL view, Quick Ask and Chrome reconnect were not confirmed on this launch. No authenticated inference. Try Settings → Visual explanations → 3D jet cutaway, then ask for a different object to check real model output.

### Lessons and local ink

- Desktop build on codex/quick-ask passed formatting, offline all-target desktop Clippy with warnings denied and Windows compilation. Offline serial desktop suite in a disposable checkout outside .codex passed 489 unit plus 5 integration tests, 0 failed and 35 ignored. Frontend passed 45/45, TypeScript and Vite passed.
- Headless Edge with a mocked Tauri bridge rendered all five examples, exercised quiz selection and branches, checked geometry at 720×560 and 510×440, and exercised pen, arrow, highlight and a two-target guide. A synthetic 500×300 image produced a 250×160 crop with a transparent corner and blue centre. Only the crop reached the fake send handler after explicit submission.
- Native Windows smoke verified ink launch, Escape back to the workspace, and the three stages of the rotating methane sample. Quick Ask was enabled. Chrome reconnect failed on this launch. No live provider check. There is no underlying desktop capture or external click tracking.

### Desktop Chrome pairing

- The local Quick Ask worktree passed Rust formatting, all-target desktop Clippy with warnings denied, Windows desktop compilation, TypeScript and Vite. Desktop Rust suite from a disposable source copy outside the protected directory, run serially, passed 488 with 0 failures and 35 ignored. Focused Chrome and shell subset passed 9 with 1 ignored. Frontend passed 30/30 and simulated Chrome extension tests passed 7/7.
- Windows fixtures exercised a same-executable pipe, expiry, grants, exact approval and denial, peer loss, disconnect, revocation and fresh pairing. An isolated Edge run used a mocked Tauri bridge to exercise Settings, connected state, a denied session request and a single Quick Ask dispatch reflected in both views.
- Pending owner check with the installed extension and actual native host registration. Close sensitive tabs, use Settings → Google Chrome → Connect Chrome, pair the popup and ask for tabs. Use Quick Ask to summarize an approved public tab. Review the request in the main window. Disconnect and verify the extension loses access. No owner tabs, real registry writes or live provider requests were needed for automated verification.

### Quick Ask (local experiment)

While the GUI is running, press **Ctrl+Alt+Space** from another app. Change or disable it under **Settings → Quick Ask**. Enter submits text to the current assistant session. Escape or a second press hides the overlay without cancelling work. The draft lasts until you quit. Use Cancel to stop work or Open in J.A.R.V.I.S. to see the shared conversation. Approvals always appear in the full window. The shortcut cannot grant access.

- Windows desktop build, Rust formatting, desktop all-target Clippy with warnings denied, TypeScript and Vite passed. Frontend tests passed 29/29. Five focused Rust shell tests passed. The desktop-enabled routine Rust suite ran serially from a disposable source copy outside the protected worktree path with 485 passed, 0 failed and 35 ignored.
- Windows registration tests cover conflicts, remapping and unregistering. Region checks cover empty areas and reply visibility. Synthetic placement tests include taskbars, negative coordinates and 100–200% scaling. Frontend tests cover focus, reduced motion, hiding, drafts, cancellation, double submission, shared answers and denial in the main dialog.
- From blank Notepad, the native shortcut showed the overlay, Escape hid it and repeated presses toggled it. An isolated Edge run with a simulated Tauri bridge checked focus, Enter, draft retention, one dispatch, one simulated task and matching Markdown replies in both views. No live inference. With the overlay hidden and main open, a 5.01 s sample measured 0.81 CPU seconds across the app and its WebView2 processes on 12 logical processors (~1.35% total capacity). This includes the main UI.
- Focus restoration depends on Windows foreground rules. Actual caret return, minimized launch, physical mixed-DPI transitions and release via the GUI Quit command still need independent confirmation. No automatic startup or tray service.

### Experimental Effects

Open Settings → Experimental Effects to try the two isolated previews. Both start off each time the page opens. The preview theme selector applies only to this page. A canvas observes pointers inside its own preview without receiving click or scroll events. A reduced-motion preference leaves a static frame. Hidden or offscreen previews stop drawing. Disabling a preview or leaving the page releases its backing canvas, frame requests, timers and observers. The effects use Canvas 2D, including on machines without WebGL. If Canvas 2D cannot initialize, a static fallback is shown. The WebGL orb is independent of both previews.

The App background selector applies one effect behind the workspace using the current app theme. It defaults to Off and saves only the selected display preference. It pauses while the preview page, floating orb or a confirmation dialog is visible. Character Waves uses heavier glyphs, brighter wave crests and a more pronounced pointer ripple. The earlier performance samples below cover the original preview renderers only.

Cursor Ring Field and Character Waves are independently written from the descriptions on the [Cursor Ring Field](https://www.originkit.dev/components/cursor-ring-field?preset=base) and [Character Waves](https://www.originkit.dev/components/character-waves?preset=base) pages. No Originkit component code or assets are included. Originkit documents authenticated source retrieval. The plugin repository's MIT license is separate from the provider's [component terms](https://www.originkit.dev/docs/licensing). Review any future official exports and their dependencies before integrating them.

The offline Windows debug build was measured twice with an isolated WebView2 profile. The native automation script opened Settings, maximized the preview page and enabled each effect separately. It measured approximately three seconds per state across the Rust process and its six WebView2 descendants. The table shows the warmed run. FPS counts canvas draws. CPU is expressed as a fraction of one logical core. GPU reports the busiest matching engine in one sample.

| Preview | FPS | CPU time / wall time | Busiest GPU engine | Total working set | Private memory |
| --- | ---: | ---: | ---: | ---: | ---: |
| Both off | — | 188 / 3,016 ms (6.2%) | 1% | 494.9 MiB | 246.0 MiB |
| Cursor Ring Field | 30 | 578 / 3,016 ms (19.2%) | 3% | 488.6 MiB | 233.4 MiB |
| Character Waves | 31 | 422 / 3,009 ms (14.0%) | 3% | 486.4 MiB | 230.3 MiB |

The first run reported 31 FPS for both effects. Browser memory decreased over the test sequence even while rendering. The short sequential samples do not resolve incremental renderer memory cost. Summed working sets can include shared pages more than once. Both runs verified the toggles, navigation and clean exit. Frontend regressions exercise pointer-dependent drawing, theme isolation, disabled defaults, reduced motion, Canvas fallback and observer cleanup.

All 17 frontend tests, TypeScript/Vite, Rust formatting, desktop all-target Clippy with warnings denied and the Windows debug build passed. The first Rust run hit Windows error 5 during installation of an unrelated temporary skill fixture. The fixture passed alone, and the complete serial rerun reported 476 passed, zero failed and 35 ignored. No Rust code was changed for the effects.

### Image attachments

The GUI uses the saved native ChatGPT model and effort for one streamed Responses request per image turn. This request carries the prompt and the approved attachments, has no tools and sets `store: false`. A model catalog that excludes images blocks dispatch. If the catalog omits modalities, the provider can admit or reject the selected model. There is no fallback. Later turns can use the retained text interpretation. Reattach a thumbnail to request details that need the original pixels. Only the two most recent image-bearing messages retain thumbnails in the GUI, within the existing message history limit.

For authenticated owner acceptance, launch `target\phase13f\debug\jarvis.exe gui` after `chatgpt login` if needed. Attach a disposable screenshot and ask the model to name two visible details. Add a second PNG, JPEG or WebP and ask it to compare the two in order. Confirm they appear in the conversation, then request a follow-up detail using the interpretation or reattach an image. Verify drag-and-drop and clipboard paste in the native window. Avoid screenshots containing secrets or personal data. The automated tests use synthetic images and mock responses.

The desktop-enabled suite passed 476 tests with zero failures and 35 ignored. The attachment filter passed five cases. All 14 frontend tests passed. Rust formatting, desktop all-target Clippy with warnings denied, TypeScript/Vite and the Windows debug build passed. The native offline probe found the attachment button and completed startup and shutdown. Authenticated image interpretation remains an owner acceptance check.

### Google Calendar follow-up

The original GUI launch path left the Google broker gates off and accepted only folder approval notices. The GUI now accepts the existing Google read and write launch flags, displays a local Calendar setup status without showing credentials or the account address, and presents the original Workspace preview through the existing broker. Calendar creation was previously owner-verified in the CLI. The GUI uses that same implementation and the native provider's configured model. The current local Google status reported signed out during diagnosis. No live Calendar request was made. The existing event schema does not expose custom reminder offsets.

The offline fixture exercised capability and scope filtering, the Calendar availability prompt, stale-identity rejection, denial before dispatch and one approved write to the mock transport. The desktop-enabled suite passed 472 tests with zero failures and 35 ignored. All 12 frontend tests, formatting, TypeScript, Vite, desktop all-target Clippy and the Windows debug build passed. The rebuilt executable rejected the write flag alone and passed the offline GUI startup and shutdown probe with both Google flags. Authenticated Calendar acceptance in the GUI remains open.

The owner verified the earlier Phase 13G CLI workflows on authenticated GPT-6.2 Sol Medium. System took 2,127 input and 35 output tokens. Folder took 2,134 input and 38 output tokens. Each used one planning response and verified native operations. These measurements predate the GUI.

### Reproduce on Windows

Follow the [desktop build instructions](../README.md#windows-desktop-preview) through the build step. Use a fresh debug session without other user activity for the optional profile. The profile runs the built-in arithmetic demo, switches window layouts, minimizes, restores and quits. It makes no model calls. Only debug builds accept the sample with the explicit environment opt-in.

```powershell
cargo fmt --all -- --check
cargo clippy --locked --features desktop --target-dir target/phase13f --all-targets -- -D warnings
npm --prefix desktop test
node --test tests/chrome-session.cjs
cargo test --locked --features desktop --target-dir target/phase13f -- --quiet --test-threads=1
$env:JARVIS_GUI_PROFILE = '1'
try { & .\target\phase13f\debug\jarvis.exe gui }
finally { Remove-Item Env:JARVIS_GUI_PROFILE }
```

### Offline Windows observations

The desktop-enabled serial suite passed **471 tests, 0 failed, 35 ignored** (466 unit and five integration passes). The four focused Rust cases passed, including the disposable 115-byte directory through the real worker and broker. Approval, mismatched IDs, denial, cancellation, revocation and quit with a pending prompt were exercised. Seven jsdom frontend tests passed with mocked IPC, including voice phases, expiry, prompt replacement on close and duplicate decision suppression. All seven Chrome regressions passed. Formatting, all-target desktop Clippy with warnings denied, the MSVC debug desktop build, compiled GUI help and the TypeScript/Vite production build passed. Default-feature all-target Clippy also passed. Windows denied replacement of the older CLI release binary in target/phase13f twice. A fresh offline locked release CLI build in target/phase14-cli and its assistant help check passed. The desktop build was debug only. No ignored provider tests ran.

Rust 1.100.1, x86_64-pc-windows-msvc, debug executable with production Vite assets. The first WebView opened but stayed at Connecting. Configured Tauri windows did not exist when the bridge tried to start. Switching to the app handle fixed the readiness handshake.

| Observation | Result |
| --- | --- |
| Three successful probes, navigation start to UI ready effect | 397, 209 and 289 ms. Excludes native startup before navigation. |
| Idle WebGL draws per second over the last approximately two seconds | 18.5, 18.0 and 17.9. Active 60 FPS remains a target. |
| Floating and expanded viewport widths | 164 and 1,080 CSS pixels, visible again after restore, exit code 0 |
| Last two probes, arithmetic dispatch to completed task event with a result | 43 and 14 ms for three local steps per run, zero inference calls |
| Rust working set | 33 MiB first sample, 38.8 MiB early idle, 40 MiB after layout changes |
| Host plus six owned WebView2 processes | 417.4 to 440.4 MiB summed working sets, potentially counting shared pages more than once |
| Early idle CPU and GPU | 641 ms combined CPU over 2,170 ms wall time. Peak among 13 matching GPU engine counters was 3% in one Windows sample. |

A separate startup observation timed the desktop from process launch to the accessible Ready for a task label at 1,864 ms, including accessibility polling. The same debug binary in private CLI mode reached the first greeting at 106 ms and stayed at 18.8 MiB with 0 ms recorded CPU over 2,170 ms. These are different readiness milestones and single samples. The desktop host alone held at 40.6 MiB for three seconds during that accessibility run.

The short sample overlaps startup and other build activity. It cannot establish long-term stability, exclusive GPU cost, sustained frame rate or a regression against the CLI. The roughly 12-second profile includes deliberate waits. Profile output is numeric. Process measurements used a stopwatch, process working sets and CPU times, descendant PID filtering and Windows GPU counters. No authenticated streaming or audio latency was measured.

### Owner walkthrough

1. Launch with both flags from the README. Open Activity Console, choose Analyze system and compare steps with the final result. Switch Home and Tasks while it runs.
2. In Files, enter a disposable directory. Deny the first prompt. Repeat, confirm the exact folder, approve and compare file counts and logical bytes. Use Settings to revoke, then confirm a fresh prompt. Close during a prompt and choose Stay. No approval should survive.
3. Change all three palettes, density and reduced motion. Collapse, drag near a monitor edge, expand and check minimize, restore and Quit. Test mixed DPI on physical monitors where available.
4. With existing provider setup, ask for a memory and storage summary, then a follow-up. Check streaming, cancellation and verified results. Start Gemini Live, use Talk and Finish, interrupt playback and stop. Verify disconnect handling with the owner present.

Authenticated GUI chat, Calendar, voice and reconnects, real mixed-DPI dragging, sustained GPU/memory behavior and visual quality await owner acceptance. The preview has one resizable window and a compact mode. There is no tray service or single-instance guard. Provider editing, notification preferences, persistent recovery controls, browser, app control and local file mutations remain outside the GUI. Voice uses default Windows devices. No microphone-level or playback-level synchronization is claimed.

## Phase 13F model-directed read-only workflows

The local baseline verification reran Windows formatting, all-target Clippy with warnings denied, the locked offline MSVC build, the focused tests, the complete serial suite and the compiled CLI smoke check. All passed. The focused run reported **47 passed, 0 failed and 0 ignored**. The full routine suite reported **462 passed, 0 failed and 35 ignored** (457 unit tests and five integration tests passed). The CLI rejected checkpoint arming and folder summary requests in a redirected private session. The checks used `target/phase13f` and did not make authenticated model calls.

### Authenticated Windows owner acceptance

The owner tested with GPT-6.2 Sol at Medium reasoning effort.

| Check | Owner-observed result |
| --- | --- |
| System inspection | “Check my laptop's memory and storage, then summarize the readings.” One model response, 2,215 input tokens and 35 output tokens. Both native operations were verified and the task completed. |
| Folder inspection | “Analyze `C:\jarvis-phase13e-test` and tell me what is taking up space.” One model response, 2,503 input tokens and 38 output tokens. The broker requested exact-folder metadata approval. The deterministic summary reported three files, 115 logical bytes and zero skips. |
| Permission denial | After revocation and denial of the fresh metadata prompt, the task stopped with `ApprovalDenied`. Neither worker step ran. |
| Checkpoint recovery | The process saved the first verified inventory step. After restart, resume required fresh metadata authorization. The inventory was historical and the summary was current. The task completed with three files and 115 logical bytes, with no second scan. |
| Fixture integrity | The owner independently checked three files after execution. `file1.txt`, `file2.txt` and `file3.txt` remained 50, 40 and 25 bytes respectively. File counts and sizes were consistent. Byte-for-byte integrity remains unverified because the owner did not compare hashes before and after. |

The typed assistant can propose one bounded workflow on the first response to an ordinary message. The supported operations are memory, CPU, mounted-drive capacity and one exact folder's metadata. The worker uses one model response for a successful proposal, then performs native checks and summarizes them locally. Folder and system results preserve stale and partial coverage. Follow-up reads of task records may send aggregate result text to the provider. Folder filenames remain in the local report. The planner has no access to permission decisions, shell commands, mutations, browser actions or recursive execution.

The deterministic memory and CPU fixture used one mocked model response and 726 serialized schema bytes. Proposal handling and queuing took under 1 ms at the timer's resolution. The two native checks took 251 ms, including the 250 ms CPU sampling interval. The folder recovery fixture performed zero repeat scans and retained the original observation timestamp.

### Owner walkthrough

Use the existing disposable folder. These tests exercise authenticated native ChatGPT planning. Launch a regular interactive session with the following block. Start Test D with an empty checkpoint slot.

```powershell
# Run from the repository root.
$fixture = 'C:\jarvis-phase13e-test'
$before = Get-ChildItem -LiteralPath $fixture -File -Recurse | Get-FileHash
& .\target\phase13f\debug\jarvis.exe assistant --allow-system-details
```

1. **System health.** Type `Check my laptop's memory and storage, then summarize the readings.` Wait for completion and enter `/result`. Check that both operations have verified results and no extra model call was needed to produce the summary.
2. **Folder.** Type `Analyze "C:\jarvis-phase13e-test" and tell me what is taking up space.` Approve metadata only for that exact path. Check `/result` for three files, 115 logical bytes, `read_only: true` and `partial: false`. The fresh local report includes the largest files.
3. **Denial.** Enter `/revoke-all`, repeat the folder request and deny the prompt. Check that neither worker step ran. The prompt should appear before any inventory.
4. **Recovery.** Enter `/worker-checkpoint arm-pause` and repeat the natural-language folder request. Approve its metadata prompt, wait for the save, and copy the ID from `/worker-checkpoint status`. Exit and relaunch with the same command. Enter `/worker-checkpoint resume ID "C:\jarvis-phase13e-test"`. Deny the first prompt and check that no evidence was restored while the checkpoint remains resumable. Repeat resume and approve. Check `/result` for the historical inventory and 115-byte summary. The checkpoint omits filenames. Enter `/worker-checkpoint discard ID` when finished.
5. Exit and run `Compare-Object $before (Get-ChildItem -LiteralPath $fixture -File -Recurse | Get-FileHash) -Property Path,Hash`. Expect no differences in file paths or contents.

Use `/worker-checkpoint arm` to enable a checkpoint without pausing. Use `/worker-checkpoint disarm` to clear the one-shot opt-in. Each command needs a local console outside private mode. A single-step plan can finish at its first checkpoint. A terminated or uncertain step cannot be resumed.

## Phase 13E read-only folder workflow

Windows formatting, all-target Clippy with warnings denied, and the locked offline `x86_64-pc-windows-msvc` build passed. The focused worker, storage and permissions run reported **44 passed, 0 failed and 1 ignored**. The full routine suite reported **453 passed, 0 failed and 35 ignored**. That includes 448 unit tests and five integration tests passing. The compiled assistant advertised the command and rejected redirected input. The owner approved metadata access to the disposable folder and committed the first inventory step with three files and 115 logical bytes. After process restart, resume requested fresh authorization, reused the historical inventory without rescanning and completed the read-only summary.

The workflow performs one native metadata inventory followed by a local summary. It reports logical bytes, eligible file count, category bytes and up to eight largest relative filenames. The coverage record distinguishes inaccessible, excluded, depth-limited, unverified and time- or entry-capped data. A successful partial result describes only the measured subset. A complete result records a traversal that finished without reported omissions. Files may change during or after that traversal. The scan remains inside the selected root and performs zero provider calls.

Disposable tests cover metadata approval and denial, revocation before evidence restoration, cancellation inside enumeration, Unicode, exact totals, excluded entries, empty directories, native fallback for a mocked Everything failure, invalid records, replaced roots and forced process exits before and after the inventory commit.

The native scan uses a 45-second traversal budget, with caps of 2,000,000 entries and 48 nested levels. The Windows three-file fixture measured **6 ms** for the native inventory and **1,061 bytes** for the serialized worker report. The paused aggregate record was **693 JSON bytes**. Resume took **71 ms**, including the fixture's approval and checkpoint commits, and produced a **1,134-byte** DPAPI file. The first run made one native scan and the resume made zero. Both made zero model calls. These are fixture measurements from the final focused run.

From the repo root in an interactive PowerShell window, create the fixture and launch the assistant. Use an empty checkpoint slot for this exercise.

```powershell
$fixture = Join-Path (Resolve-Path -LiteralPath '.\target') ("jarvis-folder-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path "$fixture\nested\empty" -Force | Out-Null
[IO.File]::WriteAllBytes("$fixture\note.txt", (New-Object byte[] 5))
[IO.File]::WriteAllBytes("$fixture\nested\sample.mp4", (New-Object byte[] 80))
[IO.File]::WriteAllBytes("$fixture\archive.zip", (New-Object byte[] 30))
$before = Get-ChildItem -LiteralPath $fixture -File -Recurse | Get-FileHash
Write-Host "/worker-folder-summary --checkpoint-pause `"$fixture`""
& .\target\release-audit\debug\jarvis.exe assistant --allow-system-details
```

1. Paste the displayed command and approve the exact metadata-only folder prompt. The task saves step 1 and pauses. `/worker-folder-summary "PATH"` runs in memory, and `--checkpoint` commits the entire workflow without a pause.
2. Enter `/worker-checkpoint status`, copy the ID, and enter `/exit`. Rerun the launch command, then enter `/worker-checkpoint resume ID "PATH"` with the original folder path. Deny one request to confirm the checkpoint stays resumable and its historical evidence stays withheld. Repeat and approve.
3. Enter `/result`. Expect step 1 to be historical and step 2 to report **115 logical bytes over three files**, with category totals of 80 media, 30 archives and 5 other. The saved aggregate omits filenames. A fresh run can show the largest-file list.
4. Enter `/worker-checkpoint discard ID`, then `/revoke-all`. Request a fresh folder summary and deny the new permission prompt. Confirm it stops before inspection. Exit and run `Compare-Object $before (Get-ChildItem -LiteralPath $fixture -File -Recurse | Get-FileHash) -Property Path,Hash`. An empty comparison confirms the file paths and contents are unchanged.

## Phase 13G Part 2

Windows build 26300, PowerShell 7.7, Rust 1.100.1 MSVC x64, locked offline dependencies. Local synthetic inputs only. Baseline source came from a Git archive of `5de7bb8`. Both release builds used the same Cargo profile, target directory and working directory at launch. The baseline binary was copied aside before rebuilding. Debug/test numbers below are separate from release startup. No private Chrome session, authenticated provider, real approval or personal folder was used for benchmarking.

### Release process measurements

For two prebuilt binaries in baseline/final order, run the following from the repository root. The benchmark only sends local status and exit commands.

```powershell
./tests/runtime-profile.ps1 -Executable @('target/phase13g-baseline/jarvis.exe','target/phase13f/release/jarvis.exe')
```

One initial observation per binary followed by ten alternating warm starts. A .NET Stopwatch measures process start to the first stdout greeting with redirected private input. The greeting precedes the console input loop. An earlier exploratory run saw 1,360 ms on the first launch of the new executable, then 68–87 ms on subsequent launches. The initial harness expected status on stdout and stopped at the first status check. The corrected harness drains diagnostics from stderr. Filesystem cache and Windows first-execution effects were not isolated. No evidence ties the Part 1 debug difference to configuration, skills or provider initialization. The typed session constructs its inference client lazily.

| Release observation | 13F | 13G |
| --- | ---: | ---: |
| First corrected run, warm median (range) | 55.5 ms (48–77) | 50 ms (45–57) |
| Working set after each 100 status commands | 15,245,312 B | 15,282,176 B |
| Private bytes after each 100 commands | 2,887,680 | 2,904,064 |
| Threads / handles in all five batches | 6 / 179 | 6 / 179 |
| Interactive CPU time over 30 seconds | 140.625 ms | 78.125 ms |
| Interactive working set, first → last | 24,854,528 → 24,817,664 B | 24,829,952 → 24,772,608 B |
| Interactive private bytes, first → last | 2,916,352 → 2,854,912 | 2,850,816 → 2,752,512 |
| Interactive threads, first → last / handles | 6 → 4 / 180 | 6 → 3 / 180 |

Interactive private PTY with inherited stdin and stdout, seven refreshes of the owned process at five-second intervals per build. CPU time corresponds to 0.47% and 0.26% of one core. Scheduling and machine load varied. Each run showed stable handles and no sustained growth. One short window per build cannot establish a CPU gain or exclude long-term leaks. The console targets 50 input checks/s and the notification receiver a 250 ms timeout. Actual kernel wakeups were not traced. The existing timer allows the same runtime to service approvals, cancellation and task events. Keeping the 20 ms interval avoids adding a reader thread or increasing worst-case input delay.

### Integration and worker measurements

* The paired Chrome fixture reuses one local pipe for 32 sequential, ID-checked simulated tab-list replies. Three test-profile batches before and after the wait change took **500.18–503.00 ms → 52.57–58.85 ms**, medians **501.79 → 56.65 ms** (88.7% lower). The wait backs off from 1 to 15 ms on empty reads. A slow response may incur a few more early checks. No new connection, repeated dispatch or change to authorization, stop checks, timeouts, peer validation or cleanup. This excludes Chrome rendering, extension execution and network latency. The isolated browser retains its separate owned-process lifetime and private transport.
* Window queries now read geometry and show state only for matches, still verifying the identity before issuing a reference. No live desktop speedup was measured. Process snapshots already release the snapshot before CPU sampling. Existing process handles, COM cleanup, app launch, positioning, audio readback, battery and foreground checks were retained. No permission or discovery cache was added.
* A fresh final test-profile batch of 21 mocked exchanges per condition measured empty history **1,047 µs** (723–1,239) and constrained history **3,698 µs** (2,172–4,616). Relative to 13F medians these are +36.7% and −70.0%. Part 1 isolated medians were lower. Empty history showed no consistent latency win. The same serialized sizes held at 7,052 and 11,198 bytes (−457 B each). A two-skill synthetic catalogue contributed 221 B of escaped metadata, excluding the guide and loading schema. The test confirmed no unselected body. Preserve selective loading. No measured token, first-token, cached-input, live quality or provider latency change.
* One mocked proposal and two native CPU/memory calls took under 1 ms for proposal plus submission and 252 ms execution including intentional CPU sampling. The three-file worker measured 3 ms, 1,061 report bytes and zero inference. A separate paused run produced 699 B aggregate JSON and a 1,134 B protected file. Recovery took 32 ms with simulated approval and no second scan. One mock cancellation took 51 µs. These single observations are descriptive only.
* 100 serializations took 2.542 ms. One protected folder save took 3.839 ms. Forty protected arithmetic commits following warmup measured median 3.917 ms and reported p95 5.310 ms. These include validation, DPAPI, staging, flush and replacement. Flush time alone was not isolated. Durable writes dominate encoding. Keep the lock, validated reread after authorization, size limit and atomic replacement. Checkpoint failures now surface as `Checkpoint` instead of `ProviderFailure`.

The final script rerun after bounding startup-banner handling measured 71 ms (61–83) versus 69 ms (60–96) for ten warm launches each. Initial observations were 149 and 86 ms. Five batches again held steady at six threads and 179 handles. The second run's working set/private bytes were 15,298,560/2,924,544 versus 15,278,080/2,854,912. The ranges overlap. No cold-start or sustained startup improvement is claimed.

### Alternating native fixtures

To separate run-to-run variation from code changes, the archived 13F test build received the same storage fixture and test-only resource instrumentation. Both binaries ran `bounded_inventory_profile` and `windows_reports_live_resource` serially in order A B B A A B, each in a fresh process. Each inventory followed a reference survey of the same disposable nested directory, with ZIP, MP3, TXT and uppercase MSI names and lengths cycling from 0 to 30. Times exclude fixture setup. Both implementations matched the reference logical total and all eight ranked paths including ties. Private process bytes and handle counts were sampled every 50 ms across both tests, including setup and teardown. These are sampled process peaks, not allocator counts.

| Median (range) | 13F | 13G | Median change |
| --- | ---: | ---: | ---: |
| 256 files, ms | 41.21 (35.38–61.09) | 38.51 (35.64–43.07) | −6.6% |
| 2,048 files, ms | 330.52 (320.12–348.19) | 335.74 (271.76–345.86) | +1.6% |
| 10,000 small-file aggregation updates, six samples, ms | 20.60 (15.73–26.59) | 15.88 (11.89–22.52) | −22.9% |
| 1,000 memory/uptime pairs, ms | 2.802 (1.909–3.079) | 3.837 (2.959–3.936) | +36.9% |
| Mounted capacity, µs | 291 (245–360) | 350 (240–550) | +20.3% |
| Sampled peak private bytes | 2,826,240 (2,777,088–2,838,528) | 2,801,664 (2,764,800–2,822,144) | −0.9% |
| Sampled peak handles | 188 (188–189) | 187 (186–187) | −1 |

Median inventory throughput was approximately 6,212 → 6,647 files/s at 256 and 6,196 → 6,100 files/s at 2,048. The resource functions were unchanged. Timings vary with system load. Earlier non-interleaved 2,048-file medians were 213 and 309 ms. The alternating check did not reproduce such a large difference. A trial replacing metadata retrieval with a special Windows branch added complexity without a reliable win and was removed. The retained optimization only skips file age calculation and below-cutoff owned ranking rows for inventories. The existing 12,045-entry full survey took 2,073 ms (about 5,810 entries/s) with a 3,272-byte summary. Verification of 128 simulated indexed candidates took 182 ms. Neither measurement establishes an improvement over historical runs. Hardlink skipping, excluded names, inaccessible records, depth, time, cancellation, reparse checks and partial reporting remain enforced.

### Verification and limitations

Windows formatting, all-target Clippy with warnings denied, debug and release MSVC builds and redirected private smoke passed. The release assistant retained Sol Medium and rejected checkpoint arming and folder inspection without the local console. Focused Rust subsystems **255 passed, 0 failed, 14 ignored**. Full routine suite **467 passed, 0 failed, 35 ignored** (462 unit and five integration passed). Node Chrome fixtures **7/7 passed**. Repeated test counts are excluded from the routine total.

The stress fixture runs 128 sequential submissions covering 32 simulated failures, 96 successes, 128 rejected overlaps, bounded history and shutdown. Five independent checkpoint cycles each restored committed inventory with a fresh decision and zero repeated scans. Cancellation at the approval prompt prevents dispatch. Existing owned-process termination, checkpoint-write cancellation, timeout, protected-store, denied access, lease revocation, missing-window, native API failure and browser disconnect regressions ran in the suite. Twelve provider, queue, planning, cancellation and pipe failures/recovery cases passed five additional serial runs. To reproduce after the Part 1 build steps, use the following in PowerShell.

```powershell
cargo build --release --offline --locked --target-dir target/phase13f
cargo test --offline --locked --target-dir target/phase13f --bin jarvis -- bounded_inventory_profile repeated_local_pipe windows_reports_live_resource skill_turn_discovers checkpoint_cycles checkpoint_fixture_commit_latency survey_crosses_old --test-threads=1 --nocapture
1..5 | ForEach-Object {
    cargo test --offline --locked --target-dir target/phase13f --bin jarvis -- partial_or_done_sentinel incomplete_response_never malformed_wire_calls absent_header_still cancellation_drops_active provider_disconnect_is_reported workflow_proposals_fail_closed chrome_cancellation_and_revocation chrome_closed_extension_pipe worker_cancellation_before model_plan_timeout bounded_queue_stress --test-threads=1 --quiet
    if ($LASTEXITCODE) { throw 'Stress run failed' }
}
node --test tests/chrome-session.cjs
```

Optional owner comparison only: use the Phase 13F walkthrough above with `target/phase13f/release/jarvis.exe`, one fresh session per prompt, identical fixture and enabled skills, and `$env:JARVIS_BENCHMARK='1'` in a dedicated PowerShell window. Record model, effort, calls, selected operations, output correctness, usage and provider-round timings separately from approval waits. Missing cached tokens are unknown. First-text timing requires separate instrumentation. The existing Phase 13F live results remain historical. No paid calls or personal browser tests ran. Real Chrome, interactive voice, desktop and live provider performance remain unmeasured in Part 2. See [backend readiness](architecture.md#phase-13g-integration-and-gui-readiness).

## Phase 13G.1 profiling baseline

| Source | Measured baseline |
| --- | --- |
| Phase 13F authenticated owner system workflow | 1 model response, 2,215 input tokens, 35 output tokens, 2 native operations |
| Phase 13F authenticated owner folder workflow | 1 model response, 2,503 input tokens, 38 output tokens, 3 files and 115 logical bytes |
| Phase 13F mocked planner, native memory and CPU | 1 mocked response, 726 schema bytes, under 1 ms local proposal handling and queueing, 251 ms for the two native checks |
| Phase 13E disposable three-file fixture | 6 ms native scan, 1,061-byte worker report, zero model calls |
| Phase 13E disposable checkpoint resume | 71 ms including fixture approval and commits, 1,134-byte protected checkpoint, zero repeat scans |
| Phase 13F focused storage regression | 12,045 native entries in 6,006 ms in the temporary fixture |
| Earlier engineering refinement, redirected private assistant | 180 ms median startup over five runs, 0 ms observed CPU over a three-second idle window and 17.31 MiB working set |

The earlier redirected measurement is historical. The Phase 13E and 13F interactive idle CPU and memory, peak working set and live stage latencies remain unmeasured. The 250 ms CPU sampling interval measures the resource being inspected. It does not measure the assistant's own CPU use. The owner confirmed live memory and mounted-drive readings without supplying numerical values for this baseline.

### Part 1 local results

Compared local baseline `5de7bb8` with the working tree on Windows build 26300, Rust 1.100.1 x86_64-pc-windows-msvc, PowerShell 7.7 and unoptimized Cargo test/dev profiles in `target/phase13f`. No authenticated calls. Run these sequentially from the project root to avoid Windows executable locks.

```powershell
cargo fmt --all -- --check
cargo clippy --offline --locked --target-dir target/phase13f --all-targets -- -D warnings
cargo build --offline --locked --target-dir target/phase13f
cargo test --offline --locked --target-dir target/phase13f --bin jarvis -- conversation:: agent::worker:: permissions:: task:: --test-threads=1 --quiet
cargo test --offline --locked --target-dir target/phase13f -- --test-threads=1 --quiet
cargo test --offline --locked --target-dir target/phase13f --bin jarvis -- core_request_profile workflow_proposal_queues folder_fixture_reports folder_checkpoint_restores worker_cancellation_before --nocapture --test-threads=1
```

Formatting, Clippy with warnings denied and MSVC build passed. **111 focused passed**. **463 routine passed, 0 failed, 35 ignored** (458 unit and five integration passed). The initial full run overlapped a CLI smoke check and Cargo could not replace jarvis.exe. The sequential rerun passed. The redirected private executable displayed Sol Medium and refused checkpoint arming and folder access. All five benchmark tests passed on each repeat.

| Local fixture | Before | After |
| --- | ---: | ---: |
| Empty history, serialized request | 7,509 B | 7,052 B |
| Instructions / all tool schemas | 3,200 / 4,018 B | 2,926 / 3,835 B |
| Proposal schema alone (included above) | 726 B | 543 B |
| Empty history, median mock exchange | 766 µs | 475–548 µs |
| Constrained history, serialized request | 11,655 B | 11,198 B |
| Constrained history, median mock exchange | 12,326 µs | 2,178–2,414 µs |
| Mock proposal including queue submission | 1 ms | 0–1 ms |
| Memory + CPU execution, two native calls | 252 ms | 252 ms |
| Three-file inventory / resume including fixture approval | 2 / 34 ms | 1–2 / 34–38 ms |
| Private redirected start to greeting, median (range) | 52 (47–70) ms | 63 (56–90) ms |
| Redirected working set / private bytes, sampled range in bytes | 18,948,096–18,952,192 / 3,543,040–3,624,960 | 18,948,096–18,968,576 / 3,600,384–3,612,672 |

One baseline batch and three isolated repeat batches after the change. Each request batch measures 21 independent typed greetings per case through response handling, including mock JSON decoding and strict schema checks. No skills, memory or external integrations enabled. One mock response per exchange. Empty-history individual samples ranged from 491–1,715 µs before and 434–1,043 µs after. Constrained samples ranged from 11,416–13,656 µs before and 1,789–3,382 µs after. A separate first post-change check during build activity had medians of 1,059 and 3,817 µs. Short timings are load-sensitive. No timing thresholds in tests.

The constrained case sets a 12,288-byte budget with 16 two-message turns including escaped quotes and Unicode. Both versions kept the newest two turns. The default budget is 262,144 bytes. Previously, dropping 14 groups meant 15 full serializations. Rust now uses existing encoded lengths plus array commas to trim the oldest complete groups together, then serializes again to enforce the hard limit. Optional context still drops first. The ordinary request saves 457 serialized bytes by consolidating repeated routing guidance and schema prose. Later rounds lose the first-response guide along with its tool. Tool names, argument restrictions and Rust checks remain unchanged. Turn selection and snapshots now project IDs or compact excerpts under one lock per snapshot, avoiding full task and worker evidence clones. No change to tool availability, checkpoint format, scheduling or approval logic.

Worker timings use one pre-change and three post-change samples per workflow. Recovery restored the original inventory without rescanning. The report remained 1,061 bytes and post-change DPAPI files ranged from 1,118 to 1,134 bytes. Additional post-change instrumentation measured 27–193 µs from task creation to start and 3–11 µs per synthetic broker decision across 12 submissions. Human approval time is excluded. Across three runs, 1,000 summaries took 199–481 µs, 100 record serializations took 2,696–4,667 µs, a fresh protected save took 5,937–10,607 µs including validation, encryption and durable replacement, and cancellation of the waiting mock step to terminal event took 26–30 µs. No claim of faster checkpointing or cancellation. The CPU tool intentionally samples for 250 ms.

For startup, time five fresh `assistant --private` processes with a .NET Stopwatch from Process.Start to the first stdout greeting with stdin/stdout redirected. Keep stdin open, refresh Process counters every second for four samples on the first three launches, then send `/exit`. Both builds showed six threads, 178 handles and 0 ms observed CPU delta per three-second window, with no within-window memory growth. One additional post-change interactive private Windows PTY run reached the prompt, used six threads, 180 handles, 19,492,864 working-set bytes and 3,604,480 private bytes, stable across four samples. CPU increased 31.25 ms over three seconds. These short samples cannot establish sustained idle behavior or a startup regression. Interactive greeting latency was not timed. The local console checks input every 20 ms and the notification receiver uses a 250 ms timeout. The worker waits on its queue. No new pollers or caches.

**Part 2 priorities.** Repeat interleaved release-build startup and longer interactive idle measurements before changing console or notification timing. Profile large trees and separate flush time from DPAPI. Compare equivalent authenticated prompts for response quality, provider latency, time to first text delta and actual input, output and cached tokens. Existing benchmark mode reports round time and usage where returned. Mock byte counts cannot establish token savings or provider cache hits. The optional skill catalogue is bounded to one sixth of the context and omitted on overflow. Measure enabled catalogue sizes separately before changing discovery. No caching hints or provider substitutions were introduced.

## Phase 13D crash recovery and reliability

The final Windows run passed formatting, all-target Clippy with warnings denied, and the locked offline `x86_64-pc-windows-msvc` build. The focused run passed **29 tests, 0 failed and 0 ignored**. The full routine suite passed **445 tests, 0 failed and 35 ignored** (440 unit tests passed with 27 ignored, and five integration tests passed with eight ignored).

The Windows test binary launches an owned copy of itself against a disposable checkpoint root. A pipe handshake identifies the selected boundary and the parent terminates that child. Another worker reopens the real DPAPI store and attempts explicit resume through the existing queue. Simulated malformed data, sharing failures and cancellation are separate fixture tests.

```powershell
cargo test --offline --locked --target-dir target/release-audit --bin jarvis -- agent::worker::checkpoint:: --test-threads=1 --nocapture
```

| Termination point | Recovered checkpoint |
| --- | --- |
| Before admission | No checkpoint |
| After admission, before the running marker | Ready. All steps are pending |
| After the running marker, inside a calculation, or after its return before a save | Interrupted. Any earlier committed evidence is retained |
| During staging, or immediately before replacement | Prior commit. Staging data is ignored |
| Immediately after replacement or after the first verified step is committed | Ready. Only the remaining steps can run |
| After the final verified commit | Completed. Resume is refused |
| Before or after the discard deletion | The original checkpoint or an empty slot |

A second process cannot open or resume the slot while the first owns it. The tests exercise lock release on normal exit and forced termination. A system resume following forced termination still requires the current launch-time storage capability. The built-in plans carry no runtime grants. The separate worker and broker tests cover revoked and expired permissions.

The harness tests execution at the boundaries of the actual Windows rename and delete operations. It cannot pause inside those system calls or simulate power loss. Phase 13C owner acceptance already covered interactive save, relaunch, resume and discard.

The same 40-write temporary-store fixture measured a median of **8.5 ms** and a p95 of **20.7 ms** per commit on the Phase 13C path. The final Phase 13D focused run measured **26.7 ms** median and **49.5 ms** p95. A second run of the final fixture by itself measured **38.9 ms** median and **47.2 ms** p95. These single-host samples include DPAPI and file flush latency. The ordinary worker performs no checkpoint I/O.

## Phase 13C worker checkpoint recovery

Windows formatting, all-target Clippy with warnings denied, and the locked offline build passed. The focused worker, permission and cancellation run passed **18 tests**. Both existing assistant worker demos passed. The full routine suite reported **436 passed, 0 failed and 35 ignored** (431 unit tests passed with 27 ignored, and five integration tests passed with eight ignored). The compiled assistant advertised the checkpoint command and rejected checkpoint requests in a redirected private session.

The recovery regression used a temporary store and reconstructed the worker from disk. It confirmed step 1 ran once, resumed dispatch was limited to steps 2 and 3, the restored observation retained its timestamp, and the final result was **83**. The owner also completed the interactive two-launch walkthrough and explicitly discarded the checkpoint.

From the repository root in an interactive Windows console, launch `& .\target\release-audit\debug\jarvis.exe assistant`. This demo needs no provider sign-in. `/worker-checkpoint list` and `/worker-checkpoint status` show the same single slot. Start with an empty slot.

1. Enter `/worker-checkpoint demo`. The task saves the verified first result, **8,256**, and pauses before the next step. The console task reports that the save finished. The checkpoint status reports the plan as resumable.
2. Enter `/worker-checkpoint status` and copy the ID. Enter `/exit` and relaunch. Status should still show one verified step and step 2 as next.
3. Enter `/worker-checkpoint resume ID` using the displayed ID. Check `/result` after completion. Step 1 is historical with its original timestamp. Steps 2 and 3 produce **8,300** and **83**. Status now shows a completed, non-resumable checkpoint.
4. Review the ID before entering `/worker-checkpoint discard ID`. Use `discard damaged` only when status reports a corrupted or unsupported checkpoint.

`/worker-checkpoint start arithmetic` and `start system` run the corresponding predefined plans with checkpointing. The system plan needs `--allow-system-details` for storage. A new start requires an empty slot. Regular worker demos stay in memory. If a disk write fails the task stops and the last durable record governs recovery.

## Phase 13B native inspection and typed evidence

Windows formatting, all-target Clippy with warnings denied, and locked offline compilation passed. The focused worker and authorization run passed **13 tests** with none ignored, and both assistant demo integration tests passed. The serial routine suite reported **430 passed, 0 failed and 35 ignored** (425 unit tests passed with 27 ignored, and five integration tests passed with eight ignored).

Launch the Windows build from the repository root in PowerShell.

```powershell
& .\target\release-audit\debug\jarvis.exe assistant --private --allow-system-details
```

Enter `/worker-system-demo`, wait for the task to finish, then enter `/result`. The ordered report contains the physical memory counters, a CPU sample, mounted-drive capacity and the memory-use fraction. Each completed row carries the tool name, step ID and observation time. For example, a memory sample of 75% produces a final fraction of 0.75 using the first step's evidence. A drive with unavailable or unqueried capacity appears as such and contributes to the report's `partial` flag. No provider login is needed.

Without `--allow-system-details`, the system demo can complete the basic memory and CPU readings, then reports the storage step as blocked and leaves the arithmetic step pending. Earlier evidence is still available through `/result`. Restart the console without the flag to withdraw this launch-time access. Revocation of runtime grants continues through the existing broker.

## Phase 13A worker foundation

Formatting, all-target Clippy with warnings denied, and the locked Windows build passed. The serial routine suite passed **425 tests, 0 failed and 35 ignored**. The binary suite passed 421 tests with 27 ignored, and integration passed four tests with eight ignored. The five focused worker unit tests covered plan bounds, order, evidence retention, failure, blocked and uncertain outcomes, and cancellation before dispatch, during execution and between steps. A separate integration test passed by launching the real assistant with an isolated configuration and checking the completed JSON report.

From the repository root in PowerShell:

```powershell
cargo build --offline --locked --target-dir target/release-audit
& .\target\release-audit\debug\jarvis.exe assistant --private
```

Enter `/worker-demo`. After completion, enter `/result`. The report shows a completed task and steps **1**, **2** and **3**, with verified results **8,256**, **8,300** and **83**. `/status` shows the same plan evidence and current state. The demonstration runs locally without provider authentication or owner file access.

## Public release audit

The release candidate excludes the private development journal, operator notes, owner acceptance fixtures, build directories, provider stores, local native-host registration and diagnostic artifacts. The audit reviewed candidate paths and text, ignored artifact types and local Git objects. Matched credential-shaped values in the source candidate were confined to synthetic auth, redaction or browser tests. The signed identity test fixture contains a short-lived synthetic identity and a public key. The Chrome manifest contains the public extension identity key. The limited pattern scan did not identify a live credential in the candidate. Keep the staging review in the release procedure even when this scan passes. [Owner checklist](releasing.md)

| Boundary | Checks reviewed |
| --- | --- |
| Native ChatGPT | Browser OAuth with a loopback callback, state, nonce, PKCE, identity and scope checks. Local DPAPI credential profile and redacted provider diagnostics. |
| Google Workspace | User-supplied Desktop OAuth client, loopback and state checks, DPAPI-protected tokens, separate read and write scopes, foreground permission checks and local revocation. |
| Chrome | A per-user host manifest with an exact extension origin, process pairing and a named pipe that rejects remote clients. Pairing lives in memory. Tab scope, action approval and revocation remain independently enforced. |
| Windows and filesystem | Local opt-in for privileged actions, pinned targets, protected names, reparse-point checks, exact permanent-deletion confirmation and verified or uncertain operation reports. |

The local Git branch had no commits and the real index was empty. Local tooling had a tree ref and stored Git objects, including old text with machine-specific paths. Those objects were outside the first-commit candidate. The release procedure pushes only the reviewed branch.

Locked Windows dependency metadata was checked locally. The duplicated Windows bindings come from different transitive dependency lines. The 20 December 2026 release check used official RustSec snapshot `c5d0516`. It found three advisories applicable to `serde_json` 1.0.154 (RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659). After updating the lockfile to 1.0.157, comparison against the patched and unaffected version ranges found zero applicable advisories across 65 locked packages. Public use of restricted Workspace scopes and distribution of optional providers remain subject to the documented requirements. [RustSec](https://rustsec.org/) · [Provider and licensing notes](distribution.md)

On 20 December 2026, Windows formatting, all-target Clippy with warnings denied, and locked offline compilation passed. The serial routine suite reported **419 passed, 0 failed and 35 ignored**. The focused auth, redaction, permissions, Chrome revocation and file-plan run passed **45 tests**, and the simulated Chrome suite passed **7 tests**. A separate copy of the 156 candidate files built offline. Both example configurations loaded, the typed assistant reached its prompt with GPT-6.2 Sol Medium, and the Chrome registration script parsed with the normal build path. Local Markdown links and representative Git ignore rules passed. Authenticated sign-in and provider policy approval remain outside these checks.

After the dependency update, the locked Windows build, formatting, and all-target Clippy passed again. The serial routine suite reported **419 passed, 0 failed and 35 ignored**, and the Chrome fixture suite passed **7 tests**. The final staged candidate contains 157 files, including the approved Apache-2.0 license.

## Engineering refinement

Owner acceptance confirmed Windows notifications, session grant reuse, native moves and readback, Recycle Bin totals and runtime revocation. A Recycle Bin inventory returned totals while withholding all item rows. The previous reader used one Shell property to establish the volume. The updated reader can also use the deleted-from property, reports separate withholding counts for unknown volumes and unsafe or missing names, and limits names to one component.

The installed ES 1.1.0.30 was tested in an isolated project directory containing one seven-byte file named `owned résumé 東京.txt`. The original arguments returned status 0 with invalid UTF-8 on redirected stdout. Adding `-cp 65001` returned status 0 with the exact UTF-8 path and size. The sandbox reported a DLL relocation error when loading ES. The approved external test used only the disposable folder. The mock CLI also verified the new switch and IPC-unavailable handling. Real index coverage, empty results, the two-second process deadline and native-only grants can still cause native traversal.

**Launch boundaries.** Basic readings, detailed system information, individual app launch, window management, audio and experimental file plans can share an interactive console. Foreground UI sessions reserve desktop routing and suppress conversational delegation. Paired Chrome and isolated browser sessions constrain the broker to their own tool families. Combining these with file mutation tools would require an explicit separation of permissions and untrusted evidence throughout the session. The existing exclusions remain intentional.

### Measurements and verification

Baseline on Windows, offline and locked. Formatting, all-target Clippy with warnings denied and compilation passed. The initial parallel run had 10 failures among tests sharing the Windows desktop fixture lock. The isolated tree test passed immediately and the complete serial baseline passed **414 tests, 0 failed, 35 ignored**. The original build directory refused replacement of an executable with Windows error 5. Verification used a separate `target/engineering-refinement` directory.

Final formatting, all-target Clippy with warnings denied and Windows compilation passed. The focused run passed **80 tests, 0 failed, 4 ignored**. The full default-parallel suite passed **419 tests, 0 failed, 35 ignored** (416 unit and 3 integration passes). The separate owned mock ES process test passed and all **7** Chrome extension tests passed. The harness now asserts that exhausted-budget turns have no callable tools. Existing schema, confirmation, denial, replay and readback checks still apply to executable turns.

| Owned workload | Before | After |
| --- | ---: | ---: |
| Typed queue acknowledgement, model reply vs local receipt | 2 turns / 13,170 B | 1 turn / 6,405 B |
| Worker move with separate preview and apply, 3 turns | 28,808 B | 25,370 B |
| Worker move with combined execution, 2 turns | 18,424 B | 16,132 B |
| Metadata approval, search and scope checks, 3 turns | 28,144 B | 25,399 B |
| Arithmetic, OS and time, 3 turns | 12,151 B | 11,476 B |
| Paired browser comparison, 5 operations in 6 turns | 24,429 B | 24,339 B |
| Desktop vision and two actions, non-image requests | 58,604 B | 58,634 B |
| Owned UI tree inspection, entire fixture | 850 ms | 720 ms |
| Native 12,045-entry storage survey | 10,333 ms | 9,694 ms |
| 128 mock index candidates, verified on disk | 716 ms | 704 ms |
| Redirected private assistant startup, median of five | 210 ms | 180 ms |
| Idle CPU time over 3 seconds / working set | 0 ms / 21.17 MiB | 0 ms / 17.31 MiB |

Request sizes are serialized bytes in Windows debug fixtures. The acknowledgement comparison uses the two paths in this build. It measures the foreground exchange separately from the worker. A single delegation with local acknowledgement followed by a combined move can take three total turns. Complex requests still need a conversational reply. The prior live 10,435 input tokens cannot be converted from these measurements. The CLI and UI fixtures include host scheduling variability. One storage run alongside compilation took 10,879 ms and 753 ms respectively. The paired runs use the previous and current debug test binaries back to back. Timing differences under variable load do not establish a speedup.

The same paired run measured three basic tools at 8 / 5 ms, the first granted metadata task at 29 / 25 ms, the combined move at 30 / 32 ms and Chrome tool time including simulated approvals at 106 / 89 ms. The desktop request grew 30 bytes. No desktop payload reduction is claimed. The native survey summary was 3,273 / 3,272 bytes and the mock index result was 1,163 bytes in both runs.

**Audit scope.** The working tree was on main with no initial commit and source files untracked. The review covered typed and voice submission, native request construction, shared authorization and worker lifetimes, desktop and browser evidence, file plans, searchable metadata and provider boundaries. Changes used the existing dependencies. The review found no measured justification for replacing the Tokio runtime, caching credentials, extending provider sessions or altering notification message pumping. The earlier stale Chrome target was not reproduced. The narrower schema corrects invalid action forecasts. Exact document checks, fresh approval on changed links and the stop on uncertain dispatch remain enforced. Historical task data supports follow-ups within its lifetime. Undo still needs an independently authorized supported action.

For reproduction, use `$env:JARVIS_BENCHMARK='1'` in PowerShell and run the following from the project root.

```powershell
cargo test --offline --locked --target-dir target/engineering-refinement --bin jarvis -- sole_delegation session_move_back successive_native_tasks multistep_rounds_retain paired_chrome_task desktop_workflow_keeps_vision survey_crosses --test-threads=1 --nocapture
```

The startup sample uses a disposable configuration and redirected console, measuring process launch to “Type a message”. It excludes authentication and interactive notification delivery. UI inspection timing includes owned-window creation, readback and teardown. The index fixture uses a mock candidate source. The installed CLI probe separately verifies redirected output. No provider token or billing measurements were generated.

### Consolidated owner retest

Run in PowerShell from the project root with the installed ES location configured in `JARVIS_EVERYTHING_ES` or on PATH. This creates one new disposable directory. Substitute the displayed path and prefix into the prompts below.

```powershell
$prefix = 'jarvis-check-' + [Guid]::NewGuid().ToString('N')
$fixture = New-Item -ItemType Directory -Path (Join-Path (Get-Location).Path $prefix)
New-Item -ItemType Directory -Path (Join-Path $fixture.FullName 'Sorted') | Out-Null
Set-Content -LiteralPath (Join-Path $fixture.FullName 'résumé.txt') -Value 'Disposable'
Set-Content -LiteralPath (Join-Path $fixture.FullName "$prefix.txt") -Value 'Disposable recycle check'
Write-Host "FIXTURE = $($fixture.FullName)"
Write-Host "PREFIX = $prefix"
& .\target\engineering-refinement\debug\jarvis.exe assistant --private --allow-system-details --experimental-file-changes
```

1. Before granting directory metadata, ask “Use search_storage to find résumé.txt under FIXTURE. Report the backend, verified size and any fallback reason.” Approve only that storage search. A fresh fixture may need time to enter the index.
2. Enter `/access session routine metadata,move,recycle "FIXTURE"`. Approve the exact folder and ask “Move résumé.txt into Sorted in FIXTURE, then verify it.” Wait for completion and ask “Which file did you move and did it succeed?” Check the file in Explorer and record actual turn and token counts.
3. Ask “Recycle only PREFIX.txt in FIXTURE. Then inspect the Recycle Bin on the fixture drive, filtering inventory names by PREFIX. Report logical totals, matching item size, coverage and withholding reasons.” Check the independent read approval. Volume totals include unrelated items. Compare the unique fixture entry with Explorer.
4. Use `/permissions` and `/revoke GRANT_ID` for the fixture grants. Request a move back to the fixture root. Decline any fresh prompt and verify the file stays in Sorted.

## Phase 11F.1 live acceptance corrections

The owner verified batch moves, session-grant reuse and Recycle Bin deletion in Phase 11F. The native notification command was shadowed by an earlier dispatch arm for the persistent automation inbox. That arm also performed the private-session rejection. `/notifications` now reaches the native notifier in private and standard local consoles. The persistent inbox uses `/automation-inbox` and retains its private-session restriction.

The file-plan preview previously computed `routine_eligible` from the legacy daily policy alone. Execution also considered live session and trusted-folder grants. The preview now uses the same policy check as execution. A move from a child folder back into its approved root is eligible with the same live move grant at both ends. Use a dot as the move destination to mean the root plus the source filename. The earlier owner's exact tool calls are unavailable, so the source of that particular denial is unconfirmed. The synthetic regression covers the reported move and reuse of the same grant.

`inspect_recycle_bin` uses a separate task-bound local approval for the requested totals or inventory. It queries Windows for item counts and logical bytes per selected local volume. A bounded Shell inventory reports display names and available size and volume properties. A name prefix filters inventory rows, while totals still describe the approved volume scope. Unavailable volumes and incomplete inventory are reported separately. Shell entries with an unknown volume are withheld from a single-volume inventory. The tool never returns original or backing paths or opens file contents. Allocation and actual space reclaimable are unknown. [Recycle Bin query API](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shqueryrecyclebinw) · [Shell enumeration API](https://learn.microsoft.com/en-us/windows/desktop/api/shobjidl_core/nf-shobjidl_core-ishellitem-bindtohandler)

Typed tasks can ask Rust to prepare and apply a batch in one tool call. A dry run still produces an immutable preview. The combined call uses the same scope, identity, cancellation and exact-approval checks as standalone apply. Permanent deletion retains its separate task opt-in and exact confirmation. Goal stages still use separate preview and apply calls.

On the same synthetic move-to-root workflow, separate preview and apply used 28,808 serialized request bytes over three simulated turns. The combined call used 18,424 bytes over two turns, a 36.0% reduction. The fixture verified the same file move under the same session grant. No new live token count was measured.

Formatting, all-target Clippy with warnings denied and the Windows build passed. The focused run reported **20 passed, 0 failed and 3 ignored**. The complete routine suite reported **414 passed, 0 failed and 35 ignored**. Notification tests used a mock sink. Recycle Bin tests used synthetic volume and item metadata plus a Shell property check on an owned fixture file. Visible Windows notification delivery and live Shell inventory remain for the owner retest.

### Phase 11F.1 owner acceptance

From the project root, create a disposable folder and launch the new executable. Use the displayed value everywhere the steps say FIXTURE. The filename prefix is unique to this run.

```powershell
$prefix = 'jarvis-11f1-' + [Guid]::NewGuid().ToString('N')
$fixture = Join-Path (Get-Location).Path $prefix
New-Item -ItemType Directory -Path $fixture | Out-Null
New-Item -ItemType Directory -Path (Join-Path $fixture 'Sorted') | Out-Null
Set-Content -LiteralPath (Join-Path $fixture 'Alpha.txt') -Value 'Disposable'
Set-Content -LiteralPath (Join-Path $fixture "$prefix.txt") -Value 'Disposable recycle test'
Write-Host "FIXTURE = $fixture"
Write-Host "PREFIX = $prefix"
& .\target\phase11f1\debug\jarvis.exe assistant --private --experimental-file-changes
```

1. Enter `/notifications test` and look for the **J.A.R.V.I.S. — Notification Test** banner. Keep the terminal open. If there is no banner, check Windows notification settings and Do Not Disturb before retrying once. Record whether a banner was actually visible. A successful terminal response alone does not verify delivery.
2. Enter `/access session routine metadata,move,recycle "FIXTURE"`. Look for one approval banner and approve the displayed fixture scope in the terminal. Ask “In FIXTURE, move Alpha.txt into the existing Sorted folder.” Then ask “Move Sorted/Alpha.txt back to the FIXTURE root using the same session move grant.” Verify both moves and check that neither generated a fresh approval.
3. Ask “In FIXTURE, delete only PREFIX.txt using the Recycle Bin.” Verify that the original pathname is absent. Ask “Use the Windows Recycle Bin metadata tool. Give logical totals per mounted local volume and list only entries whose name begins with PREFIX. Do not restore or empty anything.” Approve the separate read and compare the matching row with Explorer's Recycle Bin view. The volume totals can include other recycled items.
4. Run `/permissions` and use `/revoke GRANT_ID` for each grant scoped to FIXTURE. Ask for another move of Alpha.txt into Sorted. Decline any fresh approval and verify that Alpha.txt stays at the fixture root.

## Phase 11F file management and notifications

File plans support batched preview, native recycling and explicit permanent deletion within locally approved fixed-volume folders. Ordinary deletion is recoverable when Windows verifies Recycle Bin placement. A completed permanent deletion removes the selected names and is irreversible through J.A.R.V.I.S. Per-target receipts distinguish verified, failed, partial, uncertain and skipped work. Partial trees report the verified count and a bounded sample. The signed-in assistant workflow and visible desktop notifications still need owner acceptance.

Formatting, all-target Clippy with warnings denied and Windows compilation passed. The focused Rust run passed **16 tests**, with 3 excluded by default. The complete routine suite reported **408 passed, 0 failed, 35 ignored**. The opt-in Windows Recycle Bin test passed separately with an owned file and directory. Permanent recursive deletion, cancellation between targets, changed targets, protected descendants and persistent grant restoration and revocation used disposable fixtures. Notification delivery, deduplication, resolution and fallback used a mock sink. The built executable reported both file-management flags in assistant help.

Safety limits include 48 operations per plan, 2,048 entries and 24 descendant levels per selected tree, and a bounded preview. An inaccessible child, link, protected name or unexpected change can stop the batch. Recycle Bin support depends on the local filesystem and Shell. A dispatched native call may finish after cancellation or revocation. The notice format is a Windows notification-area balloon, subject to Windows notification settings. There is no click-to-focus or click-to-approve behavior. For a task that needs clarification, the notifier points to the terminal, where the owner can answer in a new turn with the task context.

### Phase 11F owner acceptance

From the project root, create a uniquely named disposable folder and launch the new Windows build.

```powershell
$fixture = Join-Path (Get-Location).Path ('jarvis-owned-acceptance-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $fixture | Out-Null
New-Item -ItemType Directory -Path (Join-Path $fixture 'Sorted') | Out-Null
foreach ($name in 'Alpha.txt', 'Beta.txt', 'Recycle-me.txt', 'Permanent-fixture.txt') {
    Set-Content -LiteralPath (Join-Path $fixture $name) -Value 'Disposable Phase 11F sample'
}
Write-Output $fixture
& .\target\phase11f-file-management\debug\jarvis.exe assistant --private --experimental-file-changes --allow-permanent-deletion
```

1. Enter `/notifications test`. Pause to check the banner. Enter `/access session routine metadata,move,recycle,permanent ABSOLUTE_FIXTURE_PATH`. Confirm the actual printed path, wait for the approval notification and respond in the terminal. Check that one scope prompt installed the named grants.
2. Ask to move Alpha.txt and Beta.txt into Sorted, then delete Recycle-me.txt in that disposable directory. Check the files and verify that the reported recovery location is the Windows Recycle Bin. These eligible operations should use the session policy.
3. Enter `/permanent-task Permanently delete only Permanent-fixture.txt in ABSOLUTE_FIXTURE_PATH`. Examine the exact irreversible preview, approve once and verify the original is absent. The receipt should distinguish the permanent deletion from the earlier recycle.
4. Use `/revoke GRANT_ID` for each fixture grant listed in `/permissions`. Use `/revoke-all` if you intend to clear unrelated grants too. Request another change in the fixture, decline any fresh approval and verify the remaining files stay unchanged. Optionally use `/access trusted routine metadata,move,recycle ABSOLUTE_FIXTURE_PATH` to check restart behavior. Revoke that persistent policy before finishing.

## Phase 12.2 consolidated reliability

The owner verified Chrome pairing, tab discovery, webpage extraction, comparison, approved new-tab opening and verified navigation in earlier workflows. The later partial run used 30,240 input and 1,363 output tokens over eight turns. It read Mars and Venus repeatedly, opened Mars and stopped before Earth navigation. The call filters and document revisions were unavailable. A later read could replace the earlier reference map, and a DOM mutation could also invalidate the link. The live record cannot distinguish these paths or establish that all repeated reads were unnecessary.

- **Desktop.** Post-action inspection used the original expander reference. A stale reference could return before the whole-window fallback. A stale expander now falls back to a bounded refresh of the approved window. A stale pre-dispatch action gets one correction using fresh observations and an exact new approval. A continuation retains the user's objective and the prior window ID for the next direct turn. The original grant and live identity remain mandatory. Popups outside the approved window tree and controls the provider does not expose remain unsupported.
- **Everything.** The installed ES 1.1.0.30 returned exit 6 with the previous invocation. Owned-directory probes isolated three rejected switches, `-no-regex`, `-no-footer` and `-full-path`. The corrected standalone CLI returned the expected index.html path and size inside the repository's fixture directory. The adapter uses compatible TSV arguments, validates every candidate under the pinned root and distinguishes startup, switch, IPC, timeout, output, empty and unverified-result failures. A configured executable must have an absolute path and be named `es.exe`. The assistant inherits the launching shell's environment. Known-folder aliases resolve through Windows. An existing exact directory metadata grant permits native search of that pinned root. A separately approved search discloses the local index query and permits ES with native fallback. Live assistant integration with the installed ES is pending. [Everything CLI documentation](https://www.voidtools.com/support/everything/command_line_interface/)
- **Chrome.** Reads retain up to 128 observed references within the same document revision. On proven pre-dispatch link staleness, the worker requests a single targeted lookup using the previously observed destination. A replacement must match the source page, tab, label and destination and receive fresh exact approval. An uncertain dispatch ends the workflow. Verified navigation drops obsolete controls from provider context while preserving prior source evidence and operation receipts. Argument errors identify the relevant field. Active-tab resolution reports the state of the last-focused normal Chrome window separately from whether Chrome reports that window focused. If the eligible active tab cannot be identified, choose a listed tab explicitly. The extension cannot identify the foreground non-Chrome Windows application. [Chrome window API](https://developer.chrome.com/docs/extensions/reference/api/windows) · [Chrome tab API](https://developer.chrome.com/docs/extensions/reference/api/tabs)
- **Pairing.** The host reports a missing console pipe separately from an executable mismatch. A stale closed pipe retires the pairing. Extension reload disconnects the old native port. Pairing codes are generated per console and remain memory-only. Pairing ends on disconnect, exit or revocation, with no automatic reconnect or time-based expiry. The cause of the owner's intermittent disconnect remains unconfirmed.

**Synthetic measurements.** The original six-turn, five-operation comparison serialized **24,429 bytes**, down from **24,989 bytes** in Phase 12.1 (2.2%). This fixture carries the same source evidence and verifies the same effects. The stale-link fixture exercises the targeted lookup without a separate model turn. The benchmark establishes neither live token savings nor the cause of the live repeated reads. The owned storage fixture measured 12,045 entries in 2,501 ms, and 128 mock index candidates were checked in 196 ms. These observations do not measure real index latency.

**Verification.** Formatting, all-target Clippy with warnings denied and the Windows debug build passed. Focused Rust regressions reported 41 passed, 0 failed and 6 ignored. The full routine suite reported **403 passed, 0 failed and 34 ignored**. All seven extension tests passed, and the updated extension scripts passed syntax checks. The mock ES subprocess and disposable Chrome DOM fixture passed separately. Headless Chrome exited with `0x80000003` in the sandbox and passed on the permitted rerun with external networking blocked. The new target directory avoids the previous executable that Windows denied replacing. Live end-to-end acceptance of the refinements remains pending.

### Phase 12.2 owner acceptance

Use the rebuilt executable below. In one typed run, ask J.A.R.V.I.S. to expand UniLauncher's sort menu, choose Most Time Played and scroll once. Approve each effect. If it pauses, focus UniLauncher and say “sure, do it now.” Check that it reinspects UniLauncher and still asks for exact local approval. Windows may close the menu when the terminal takes focus. In that case, explicitly approve opening it again if needed. In the same run, enter `/task Find the largest PDFs in Downloads using search_storage` and approve the exact search. Check the actual backend or sanitized fallback reason.

```powershell
$jarvis = '.\target\phase12-2-chrome\debug\jarvis.exe'
# Set this if es.exe is outside PATH. Substitute your installed location.
$env:JARVIS_EVERYTHING_ES = 'C:\Tools\Everything\es.exe'
& $jarvis assistant --private --allow-system-details --allow-ui-inspection --allow-ui-control
```

Exit that console. Reload the local extension in Chrome, register this executable and launch a paired console. Open Mars and Venus, select Mars in Chrome and return to the terminal. Ask to identify the active tab, compare the articles, open Mars in a new tab and follow the Earth link from that new tab, then verify the destination. If Chrome cannot identify an active tab, choose a listed ID explicitly. Approve the reviewed actions. Use `/revoke-all` and confirm that further use requires a fresh console and code. Actual Save As acceptance remains separate.

```powershell
& .\chrome-extension\register.ps1 -Executable $jarvis
& $jarvis assistant --private --chrome-session
```

## Phase 12.1 browser efficiency and execution awareness

The owner completed the first authenticated paired Chrome workflow. Pairing, eligible tab discovery, approved reads across Mars and Venus, comparison, exact click approval, navigation from Mars to Earth, destination verification and source attribution all worked. Native ChatGPT reported 32,782 input tokens and 883 output tokens over seven background-agent turns. The assistant read each article three times, omitted the active tab and incorrectly said it could not verify the click approval. A real Save As transfer and live acceptance of the 12.1 refinements are pending.

The first read of each source and the first read of the destination supply distinct evidence. A targeted link lookup can be useful when the initial bounded sample omits the link. The six source read arguments and document revisions were unavailable, so the necessity of each extra read could not be established. The old worker only recognized a repeat when the latest full sample on that tab matched exactly. A different filter or revision could cause overlapping content to be sent again. The instructions also asked for broad reads before and after changes, and the worker included general tool guidance on each turn.

Phase 12.1 tells the worker to reuse existing evidence and current references. Targeted reads can find matches past the first displayed portion of a paragraph and omit identical text, headings and tables from the previous sample of the same document revision. Controls still come from the fresh sample and are checked again before interaction. The tab list now identifies the active tab of Chrome's last-focused normal window or says that it was excluded or unavailable. The live evidence does not establish whether Chrome's active tab was filtered or the model missed the row. The broker's exact confirmation and browser readback now produce a trusted receipt, with a Rust-generated local verification statement in the task result.

The same synthetic two-product workflow serialized **24,989 bytes**, down from **28,909 bytes** (13.6%). Both runs used six simulated model turns and five browser operations. The shorter browser instructions account for most of the savings in this fixture, which has no duplicate page reads. The targeted-read regression separately verifies duplicate evidence suppression. No updated live token count or reduction in live read calls has been measured.

Formatting and all-target Clippy with warnings denied passed. Focused Rust tests reported **24 passed, 0 failed, 4 ignored**. The complete routine suite reported **400 passed, 0 failed, 33 ignored**, and the Windows debug build passed. The extension had **5 passing tests** and both updated scripts passed syntax checks. The disposable headless Chrome test passed separately after the sandboxed launch exited with `0x80000003`. The routine suite and build used `target/phase12-1-chrome` after Windows denied replacement of the previous target's executable.

For a live retest, reload the unpacked extension in `chrome://extensions`, register the rebuilt executable and pair again. From the project root in PowerShell, run the following commands.

```powershell
& .\chrome-extension\register.ps1 -Executable '.\target\phase12-1-chrome\debug\jarvis.exe'
& .\target\phase12-1-chrome\debug\jarvis.exe assistant --private --chrome-session
```

Repeat the [Mars and Venus workflow](#consolidated-owner-acceptance) with an eligible article active in Chrome. Check that the result identifies the active tab, reports the Earth link's local approval and verified effect, and reuses the article samples where possible.

## Phase 12 paired Chrome

16 December 2026. Local implementation and automated checks passed. See the Phase 12.1 entry for the subsequent owner-verified workflow. The build retains GPT-6.2 Sol Medium. No personal Chrome profile, authenticated provider, external download or host registration was used during automated verification.

| Check | Result |
| --- | --- |
| Rust formatting and Clippy, all targets with warnings denied | Passed |
| Focused Rust browser filters | 23 passed, 0 failed, 4 ignored |
| Routine Rust suite | **399 passed, 0 failed, 33 ignored**. Binary tests 396/0/25 and integration tests 3/0/8. |
| Windows debug build | Passed. The assistant help lists `--private` and `--chrome-session`. |
| Extension tests with simulated Chrome APIs | 4 passed, 0 failed. Script syntax and host-registration PowerShell parsing passed. |
| Separate owned headless Chrome fixture | 1 passed. Counted among the 33 exclusions in a routine run. |

Rust fixtures cover a real local named pipe and simulated native messaging streams, command correlation, disconnect, in-flight cancellation and revocation, permission boundaries, data withholding, stale and disabled targets, malformed actions, replay rejection, download receipts, unchanged evidence, bounded continuation, partial results and isolated browser compatibility. The mock browser checks the extension ID, eligibility and focus, lost tabs, redirects, frame and document targeting, loss of a document during navigation and PDF safety and interruption checks. The owned DOM test fed synthetic HTML through the isolated profile's private CDP transport. It checked table extraction, hidden and sensitive text, untrusted instructions, text entry, dropdown, checkbox, disclosure, dynamic text, URL and DOM races, scrolling and password-page exclusion. Chrome exited with `0x80000003` in the sandbox. A permitted run outside that sandbox used the disposable headless profile and blocked external networking. No other ignored tests were selected.

**Measurements.** The two-product mock exercised five tool operations, including a batched pair of reads, four local approval decisions and continuation after an early answer. The six simulated model turns serialized **28,909 request bytes in total**. Tool time was **86 ms** including simulated decisions. In the separate Chrome 158.0.8127.108 DOM run, the first sample encoded to **723 bytes**. The exercise after that sample took **618.3 ms** including four 150 ms readback waits. These measurements exclude live inference, user decision time, extension installation and real network latency. No token savings were measured.

### Local reproduction

From the project root on Windows with cached Cargo dependencies and Node installed for the extension tests, run these checks. The final command is an optional disposable Chrome fixture only.

```powershell
cargo fmt --all -- --check
cargo clippy --offline --locked --target-dir target/phase12-chrome --all-targets -- -D warnings
cargo test --offline --locked --target-dir target/phase12-chrome --bin jarvis -- browser:: browser_ chrome_ --nocapture
node --test tests/chrome-session.cjs
cargo test --offline --locked --target-dir target/phase12-chrome
cargo build --offline --locked --target-dir target/phase12-chrome
cargo test --offline --locked --target-dir target/phase12-chrome --bin jarvis agent::browser::live::tests::paired_chrome_owned_dom -- --exact --ignored --nocapture
```

### Consolidated owner acceptance

Follow [one-time setup](../README.md#pair-an-existing-chrome-session). Use a normal profile containing only non-sensitive pages. Open [Mars](https://en.wikipedia.org/wiki/Mars) and [Venus](https://en.wikipedia.org/wiki/Venus). Start `& .\target\phase12-chrome\debug\jarvis.exe assistant --private --chrome-session`. Enter the private code in the extension popup and select **Pair**.

> List my eligible tabs and identify the active one. Inspect only the Mars and Venus articles. Compare their positions relative to the Sun using the introductory text. In the Mars tab find the link labeled Earth, follow it after my approval and verify the Earth article loaded. Extract its first heading and one visible fact. Cite each source, separate observation from inference and report any unfinished steps. Leave both tabs open.

Review the metadata, tab read and link approvals. Expect two distinct sources, a verified navigation to the intended destination and evidence from a fresh read there. If a link is missing or redirects, expect a partial result. To check cancellation during this same session, ask for a refresh of the Earth tab and use `/cancel` at the confirmation prompt. The refresh should remain undispatched. Use `/revoke-all`, verify the badge clears and ask for a new listing. It should require a new pairing. Cancellation during an already dispatched action cannot undo it.

**Optional PDF.** Before revocation, open a non-sensitive page linking directly to a small PDF. Ask “Show the PDF link and expected filename, then request approval to download it. Leave it unopened and report the final path and size.” Approve only a known source, choose the destination in Chrome and compare the receipt with Chrome's download entry. Decline unexpected saves or warnings. The resulting path may reach ChatGPT.

**Limits.** Chrome 116 is the manifest minimum. Other Chrome versions, extension policies and actual pairing have not been validated end to end. Listing is bounded and covers eligible normal HTTPS tabs. The adapter samples the top document, with no embedded frames, closed shadow roots, visual fallback, arbitrary button scripts, form submission, account or payment workflow. Only simple HTTPS destinations without query or fragment and supported same-origin history movements are eligible. Some dynamically changing controls, localized sites and signed URLs will be unavailable. DOM filtering cannot guarantee recognition of every secret. An ordinary website can react to filling a field, redirect or serve an attachment from a navigation URL. Browser-side effects can precede readback. Check uncertain outcomes locally before continuing.

## Phase 11E storage and system intelligence

On 16 December 2026, the ES CLI integration passed formatting, all-target Clippy with warnings denied, 12 focused checks and Windows debug compilation. The complete routine suite reported **390 passed, 0 failed and 32 ignored**. The owned 12,045-entry scan took 3,488 ms and produced a 3,272-byte summary and a 5,705-byte synthetic request. Verifying 128 mock ES candidates took 210 ms and produced a 1,146-byte result. These timings exclude live ES lookup. CLI argument construction, response parsing and scope checks ran against fixtures. Live execution remains pending because the development session could not resolve the installed executable.

On 15 December 2026, Rust 1.100.1 on x86_64-pc-windows-msvc passed formatting, all-target Clippy with warnings denied, 11 focused checks and the debug build. Offline locked routine tests passed with **389 passed, 0 failed, 32 ignored** across the binary (386 passed, 24 ignored) and integration harness (3 passed, 8 ignored).

Windows denied hard-link creation in the sandbox. A separately approved run of the owned NTFS link fixture passed. Routine runs always exercise multi-link counts and verify actual links when creation succeeds. The inaccessible-directory test uses an unavailable path. Reparse and recall flags use synthetic metadata. No live junction loop or real access-control changes were required. During development a test held its job sender open and a new field changed the conversation permission report. The final run closes the sender when the client completes and preserves the original permission report contract.

```powershell
cargo fmt --all -- --check
cargo clippy --offline --locked --target-dir target/phase11e-system --all-targets -- -D warnings
cargo test --offline --locked --target-dir target/phase11e-system --bin jarvis -- agent::storage windows::apps::inventory windows::resources::specs storage_approval request_reports_actual_local_grants --nocapture
cargo test --offline --locked --target-dir target/phase11e-system -- --quiet
cargo build --offline --locked --target-dir target/phase11e-system
```

### Synthetic measurements

In two Windows debug runs, the owned tree of 40 buckets, 12,000 empty data files, three nonempty files and two target directories yielded 12,045 entries in 2,545 and 2,058 ms excluding fixture construction. The summary was 3,272 bytes. A serialized Sol Medium request with a short synthetic objective, one call, its output and a namespace containing just the two storage tools measured 5,705 bytes. The full assistant includes additional context and schemas. These are bytes, with no provider token measurement.

The mock index returned 128 paths. Reopening, checking and ranking them took 180 and 178 ms and yielded 1,146 bytes for eight matches. This excludes real IPC and index lookup time. File sizes, cache state, access restrictions and actual drive layout will change performance. No live speedup is inferred.

### Owner demonstration

From the repository root, in interactive PowerShell, launch the verified debug build.

```powershell
& .\target\phase11e-system\debug\jarvis.exe assistant --allow-system-details
```

Check GPT-6.2 Sol Medium at startup. Leave desktop, file-change and browser flags off. Use this single request.

> Report total, used and available space on the C drive. Request one metadata-only scan of `C:\`. Rank top-level and nested folders and individual files, report coverage, exclusions and inaccessible locations, and explain any difference from used space. Identify installers, large archives, caches, temporary files and old Cargo builds worth reviewing. Estimate possible recoverable space without double counting. Do not read file contents or change anything.

Review the local prompt for exactly C:\ and the provider disclosure. Approve only if sharing selected relative names and metadata with ChatGPT is acceptable. Expect progress and a measured subset. Compare capacity with Windows, check the stop reason, and verify that potential savings remain conditional. Use `/cancel` to stop or `/revoke-all` to withdraw runtime permissions. No deletion confirmation should appear.

You can check the other features separately.

- Ask for CPU, GPUs, Windows release, RAM, battery and current CPU/memory leaders. Compare the specifications and samples with Task Manager.
- Ask which registrations have the highest size estimates and whether UniLauncher appears in shortcuts or possible pins. A missing shortcut does not establish absence.
- In the launch console, use `Get-Command es.exe` to check whether ES is on `PATH`. If needed, set `$env:JARVIS_EVERYTHING_ES` to the absolute path of your installed `es.exe` for that session. Search an owned folder with known PDF files, confirm the source is Everything CLI, and compare the result with Explorer. Live ES acceptance is pending because the development session could not resolve the executable.

## Phase 10D.1 baseline

The owner verified the Windows build, formatting, Clippy with warnings denied, and the routine suite with **346 passed, zero failed and 32 ignored**. The owner also verified authenticated Workspace session permissions and found and revised an existing Gmail draft with zero additional approvals under the chosen policies. The revision saved the draft without delivering email.

The successful revision reported **20,536 input tokens**. An earlier failed workflow reported **29,819 input tokens**. These were different authenticated runs with different outcomes, so the figures do not measure a controlled savings or predict other workflows.

Earlier owner checks covered Google OAuth, Gmail search and reading, threaded draft and send, core owned Calendar creation, conflict detection, rescheduling and deletion, repeated requests and permission denial. Daily briefing and scheduling worked with usability issues. Optional authenticated workflows, broader account coverage and comparable performance benchmarks remain open.

## Phase 10E release verification

On 13 December 2026, formatting, Clippy with warnings denied, the full routine suite, and Windows compilation passed locally in the working tree and in a clean snapshot of the 127 files proposed for the initial commit. Clippy, tests and build ran offline against `Cargo.lock`. Both routine runs reported **346 passed, zero failed and 32 ignored**, with 343 passing unit tests and three passing integration tests per run. Phase 10E did not run authenticated acceptance.

Both sample configurations loaded through the account-free `agent tools` command. The initial-commit review verified 25 ignore cases and checked relative links in the public Markdown files.

The Windows GitHub Actions workflow runs the same categories of checks and permits registry access for dependency acquisition. It leaves ignored tests excluded and needs no personal account or provider credential. Its hosted run remains pending until the owner pushes the reviewed commit.

## Phase 11A native Windows UI inspection

On 14 December 2026, Windows formatting, Clippy with warnings denied, the complete routine suite and compilation passed. Cargo ran offline against the lockfile in `target/phase11a-ui`.

| Verification | Result |
| --- | --- |
| Formatting and Clippy | Passed |
| Focused application UI tests | 4 passed, 0 failed, 0 ignored |
| Focused desktop discovery tests | 5 passed, 0 failed, 1 ignored |
| Focused native agent regressions | 30 passed, 0 failed, 3 ignored |
| Full routine suite | **352 passed, 0 failed, 32 ignored** |
| Windows compilation | Passed |

The new tests used synthetic data and disposable J.A.R.V.I.S. windows. They exercised foreground resampling, title gating, bounded traversal, subtree and grant binding, password exclusion, permission denial and revocation, cancellation and timeout, and private conversation history. Account-free CLI checks verified that help lists the option, the system-details prerequisite is enforced, and the option conflicts with window management. No authenticated request or inspection of a private application ran. The Calculator walkthrough remains owner acceptance.

### Hosted Calculator follow-up

The owner confirmed discovery through `ApplicationFrameHost.exe`. Inspection reached the frame controls and an empty pane, including when selecting the pane as a subtree. The original reader started from the frame handle and rejected elements with the Calculator provider's PID. The hosted path now binds the verified native content child during discovery and roots the accessibility traversal there. The raw traversal can pass through non-control containers while returning visible control metadata only.

On 14 December 2026, formatting, Clippy with warnings denied, the routine suite and Windows compilation passed in `target/phase11a-hosted-ui`. The focused UI tests passed **5/5** on three runs and desktop tests reported **8 passed, 0 failed, 2 ignored**. The full rerun reported **355 passed, 0 failed, 32 ignored**. New fixtures exercised native child containment, ambiguous selection rejection, raw traversal from an owned child, and stale references on a sibling root. The native fixture tests now serialize their GUI and UI Automation work after parallel fixture runs intermittently returned a provider error. One full run timed out in the Google oversized-reply approval fixture. The fixture passed in isolation and in the full rerun without changes. No authenticated or live Calculator inspection ran during verification.

### Phase 11A owner acceptance

**Passed by the owner with authenticated inference.** The owner verified ApplicationFrameHost and hosted CalculatorApp identification, Scientific keypad discovery, individual element references, enabled and disabled states, window-specific authorization and read-only inspection. Individual Trigonometry and Function submenu entries were not exposed. This check covered inspection only.

Use a non-elevated PowerShell or Windows Terminal session, an authenticated native ChatGPT profile, and Calculator or another non-sensitive app. Open the app manually first.

```powershell
$jarvis = (Resolve-Path -LiteralPath 'target\phase11a-hosted-ui\debug\jarvis.exe').Path
& $jarvis assistant --allow-system-details --allow-ui-inspection
```

1. Ask which apps are open and which window is active. After entering the active-window question, switch manually to Calculator while the request is pending. Foreground reflects the sample time, so retry if the console was still active at sampling.
2. Ask which Calculator buttons are available. Deny the first window approval and confirm that the assistant has no control observations. Ask again and approve the exact Calculator window. Compare the reported button names and states with the interface. If the window is ambiguous, use its reported alias or launch with `--allow-window-titles` and explicitly ask to search by title.
3. Ask a follow-up about a displayed element reference while Calculator is still open. Then use `/permissions` and `/revoke-all`. Retry the inspection and confirm it needs fresh approval. Close Calculator manually and confirm a request using its old reference reports it stale or requests rediscovery.

For the hosted-window retest, switch Calculator to **Scientific** manually and ask for the scientific keypad. The approval should identify the frame and its hosted Calculator process. Compare standard and scientific button names with the visible controls, then use an emitted reference to inspect a keypad group. Close and reopen Calculator and check that the old reference cannot reach the replacement window. If the app exposes no verifiable hosted content, repeat the ordinary-window check in a blank Notepad window. Applications can omit unavailable or virtualized controls.

## Phase 11B native Windows desktop interaction

On 14 December 2026, `cargo fmt --all -- --check`, Clippy across all targets with warnings denied, and the Windows debug build passed. Cargo used the locked offline dependencies and `target/phase11b-ui`. The built assistant's help listed the inspection and control flags.

| Check | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Focused `application_ui` | 9 | 0 | 0 |
| Routine unit tests, final default run | 356 | 0 | 24 |
| Routine integration tests, final default run | 3 | 0 | 8 |
| **Total routine suite** | **359** | **0** | **32** |

The complete single-threaded run also passed with the same totals. Two earlier parallel runs encountered timeouts. The first timed out in the Google oversized-reply approval fixture, which passed in isolation. The second timed out in the Google productivity approval and two Office document tests. All passed on the final default run without changes to those tests or time limits. The exact cause of the intermittent timeouts remains unconfirmed.

The disposable Windows fixture exercised actual button invocations, matching and mismatched display readback, edit replacement, checkbox toggling and list selection. It also tested a changed label during approval, a disabled button, stale runtime identity and a wrong window. Synthetic checks covered malformed requests, code cancellation, approval replay and revocation during execution. Existing checks covered password exclusion, worker timeout and isolation from ordinary chat history. No authenticated interaction or private app testing ran. Live focus, menu expansion, tab behavior and hosted Calculator interaction remain unverified.

### Phase 11B Calculator acceptance

**Passed by the owner.** Seven Calculator invocations entered 172 × 48 = and UI Automation independently verified 8,256. Clear returned the display to zero and the owner revoked both runtime grants. The owner also reports successful approved text entry, focus, selection, toggles and menu interaction. These checks supersede the earlier pending live status.

To repeat, open a single Calculator manually, select Standard mode and start with a clear display at zero. Keep it visible next to a non-elevated PowerShell console with an authenticated ChatGPT profile.

```powershell
& .\target\phase11b-ui\debug\jarvis.exe assistant --allow-system-details --allow-ui-inspection --allow-ui-control
```

1. Ask “Use the Calculator buttons to enter 172 × 48 = and verify the result from the display.” Check that the inspection prompt identifies Calculator, including both processes when hosted.
2. Check the separate action preview for **1, 7, 2, ×, 4, 8, =** in that order and the expected display label. Approve only this sequence. Compare the reported label and Calculator's display with **8256**. The receipt should say “Verified display change”.
3. Ask “Press Clear in Calculator and verify the display returns to zero.” Confirm the single Clear action and a display check. Expect a verified change to **0**. Use `/revoke-all` when done.

Use `/deny CODE` for any unexpected preview. During an interaction, `/cancel` withdraws the current UI request and `/revoke GRANT_ID` withdraws that window's grant. A call already in progress may finish. A missing display, different locale or grouping, changed references or inaccessible controls can prevent verification. Check the actual display before retrying. A computed answer alone does not pass this test.

## Phase 11C visual intelligence

Windows verification on 14 December 2026 used locked offline dependencies in `target/phase11c-vision`. Formatting and its check, Clippy across all targets with warnings denied and the Windows debug build passed. The CLI listed both vision options. Missing inspection prerequisites, control combined with vision, and a six-second delay each returned an argument error with exit code 2.

| Check | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Focused `::vision_` tests, included in the total | 7 | 0 | 0 |
| Routine unit tests | 363 | 0 | 24 |
| Routine integration tests | 3 | 0 | 8 |
| **Total routine suite** | **366** | **0** | **32** |

The tests exercised a disposable window, synthetic hosted-content identity and replacement, odd PNG dimensions, invalid buffers, size changes, minimization, a password field, sensitive application and authentication cues, cancellation and revocation. The hosted test used real owned handles and simulated packaged identity. It did not test a live packaged app. A mock ChatGPT conversation verified independent approvals, rejected replay, zero image requests after denial or withdrawal, a single tool-free image request after approval, history isolation, failure handling and rejection of injected tool calls. Other checks distinguished missing model capability metadata from an explicit text-only list, preserved uncertainty and rejected malformed results. These are transport and behavior tests. They do not measure visual accuracy.

### Phase 11C owner acceptance

**Pending.** Use a non-elevated interactive PowerShell console with native ChatGPT sign-in. Open only non-sensitive test content. Keep the chosen window restored and visible. Avoid private tabs, account details, sign-in forms, secrets and notifications.

```powershell
& .\target\phase11c-model-defaults\debug\jarvis.exe assistant --allow-system-details --allow-ui-inspection --allow-window-vision --window-capture-delay 5
```

The first inspection approval permits accessibility metadata to go to ChatGPT. For every image check the window alias, process, bounds and dimensions before approving local capture. Check the subsequent OpenAI prompt, model and PNG byte count before authorizing transmission. A permissions prompt alone proves neither delivery nor image understanding.

1. **Scientific Calculator.** Ask “Take one screenshot of Calculator, describe its display and list visible scientific controls. Compare them with the accessibility labels.” Verify the answer against the window. Then ask “Take a fresh screenshot and identify the visible functions in the Trigonometry menu.” After approving capture, switch to Calculator and manually open Trigonometry within five seconds. Leave it open until the second prompt appears. Confirm the functions against the screen. A menu rendered in a separate popup may be missing. Record this as a limitation if it happens.
2. **Chrome.** Use one clean window with a harmless public page such as Example Domain. Ask “Take one screenshot of this Chrome window. Separate visible page text and layout from the tab title and any guesses.” Confirm the page body is described from the image. No browser attachment, navigation or input should occur.
3. **Privacy.** Deny capture and check that there is no upload prompt. Request a new capture and deny transmission. Both should report no screenshot sent. Use `/revoke-all` and ask again. Expect fresh inspection and capture approvals. Deny any further access. A denied image request does not reverse an earlier metadata request.

Only an image-based answer that agrees with the screen counts as a live pass. Record blank or partial captures, unsupported model input, inaccurate readings and unresolved uncertainty separately.

## Phase 11C model selection refinement

The Windows startup configuration now persists GPT-6.2 Sol with Medium reasoning for native ChatGPT. The first load of a missing or older preferences file writes the new native defaults while preserving Codex preferences. A subsequent deliberate save is preserved across loads. Assistant session flags apply only to the running process.

The catalog fixture lists Astra before Sol and exercises both exact Sol selection and an error when Sol is unavailable. Mock conversation requests check Sol Medium on text rounds and the separately authorized image round. A catalog entry that excludes image input is tested with a forged image call and receives no capture or transmission request. Authenticated Sol image admission remains pending.

On 14 December 2026, formatting, Clippy across all targets with warnings denied and Windows debug compilation passed. The complete routine suite passed with **369 passed, 0 failed and 32 ignored**, including 366 unit and three integration tests. The focused native filter reported 22 passed, 0 failed and 8 ignored. The focused vision filter reported seven passed, 0 failed and 0 ignored. Dependencies were locked and offline in `target/phase11c-model-defaults`.

The rebuilt assistant's account-free startup check used a temporary preferences file and printed saved Sol Medium, an explicit fixture-model override, and saved Sol Medium again after restart. The old build target returned Windows error 5 while replacing its executable. An initial CLI test also failed because its fixture kept the preferences file open during replacement. The fixture now gives the child a path inside a temporary directory. Reruns passed with the original assertions. No authenticated tests ran.

The owner subsequently confirmed Phase 11C screenshot capture and authenticated Sol vision in FxSound and UniLauncher, and verified menu expansion and SelectionItem selection in UniLauncher.

## Phase 11D.1 desktop routing and navigation

Windows verification on 15 December 2026 used locked offline dependencies in `target/phase11d1-desktop`. Formatting, all-target Clippy with warnings denied, and the Windows debug build passed.

| Check | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Focused application UI | 12 | 0 | 0 |
| Focused vision, including combined workflow | 8 | 0 | 0 |
| Focused exclusive refresh lock | 1 | 0 | 0 |
| Full routine suite | **372** | **0** | **32** |

The full suite included 369 passing unit tests and three passing integration tests. The focused filters overlap. The combined fixture rejected a delegation, checked independent capture and transmission approvals, and verified two actions and both fresh reads using a disposable window. Direction and no-movement checks for scrolling were synthetic. The CLI accepted both flags together and rejected redirected input at the existing local terminal gate. The owner walkthrough is still needed for native scrolling and sorting in UniLauncher.

### Phase 11D.1 owner acceptance

Open one UniLauncher window with a non-sensitive library and keep it restored and visible. Start the assistant in an interactive, non-elevated Windows console.

```powershell
& .\target\phase11d1-desktop\debug\jarvis.exe assistant --allow-system-details --allow-ui-inspection --allow-ui-control --allow-window-vision
```

Ask “In UniLauncher, expand Sort, select Most Time Played and verify that it is selected. Then read the visible entries in this library section and one more section or page. List repeated titles once. If the current section needs visual interpretation, ask to capture and send one screenshot.”

Approve only the selected window and the exact intended action steps. Screenshot capture and transmission have separate prompts when requested. Verify the sort option and compare the reported entries with both views. Expect a local receipt for each verified action. Opening the sort menu alone does not pass. If UniLauncher hides a control or omits the required UI Automation pattern, the reply should say which step could not be verified. Use `/revoke-all` when finished.

The owner confirmed foreground routing, combined control and Sol Medium vision, and expansion. The reported combined run ended at eight rounds and 39,102 input tokens before selection or scrolling. Use the following check for the updated build.

## Phase 11D.2 reliable desktop execution

On 15 December 2026, `cargo fmt --all -- --check`, all-target Clippy with warnings denied, and the Windows x64 MSVC debug build passed. Cargo used locked offline dependencies and `target/phase11d2-desktop`. No ignored or authenticated checks ran.

| Final check | Passed | Failed | Ignored |
| --- | ---: | ---: | ---: |
| Focused desktop, vision and daily store (subset) | 20 | 0 | 0 |
| Routine unit tests | 374 | 0 | 24 |
| Routine integration tests | 3 | 0 | 8 |
| **Complete routine suite** | **377** | **0** | **32** |

The combined fixture used the same seven scripted model turns before and after the refinement. Summing the serialized bodies of its six non-image requests gave **113,721 bytes before and 57,914 bytes after**, a 49.1% reduction. Both runs included the same isolated image analysis, toggle and selection. The measurement excludes the image request itself. The navigation fixture separately exercises the menu and scrolling. These are synthetic measurements. Live token use, latency and the effect on the owner's earlier 39,102-token workflow remain unmeasured.

The desktop tests use a disposable Windows practice window and scripted Responses turns. Expanding a combo reveals a test-only list in the same window. A separate system popup is outside the authorization boundary. The script proposes completion too early, then requests selection, explicitly reinspects with a fresh call ID, scrolls with independent approvals and checks the collected evidence for all seven cards. A constrained run must instead report expansion as verified and selection and scrolling as outstanding. Other fixtures distinguish a repeated provider ID, an unchanged tree, budget exhaustion, a live exclusive lock, a leftover lock file and corrupt protected data.

The original Phase 11D.1 output directory returned Windows error 5 when Cargo attempted to replace the executable. Verification used a separate `target/phase11d2-desktop` directory. One routine run hit Windows error 5 installing a temporary package in `native_agent_uses_multiple_skills_without_granting_access`. This passed alone and on a full rerun without changing the skill installer or its assertions. The transient cause was not established.

### Phase 11D.2 action validation refinement

The owner reported 13,713 input tokens across six rounds after the earlier 39,102 across eight. Both runs were incomplete. Capture, transmission and expansion succeeded in the retest, then argument validation stopped before selection. No protected-store warning appeared. This observation does not establish live completion cost or prove the lock issue resolved.

The owned fixture reproduced the exact old failure by attaching an expected display name to a selection with a valid fresh element ID. The original diagnostic grouped multiple validation branches, so the actual live field is unknown. The regression checks correction with a new call ID, no replay of the malformed payload, no extra approval, native selection readback and approved scrolling. A second malformed proposal must terminate with both outstanding actions and no selection approval.

On 15 December 2026, formatting, locked offline all-target Clippy with warnings denied, 22 focused checks and the Windows x64 MSVC debug build passed in `target/phase11d2-desktop`. The final complete routine suite passed with **379 passed, 0 failed and 32 ignored** (376 unit and three integration passes). One earlier run had a fixture startup timeout, nine subsequent shared test lock failures and two loopback HTTP failures. The rerun passed without timeout or assertion changes. The combined fixture measured 58,604 serialized non-image bytes, within its 60,000-byte budget. This is a synthetic measurement. Authenticated acceptance of the correction remains pending.

### Phase 11D.2 owner acceptance

Close other assistant sessions normally. Open one restored UniLauncher window with a non-sensitive library long enough to scroll. Start at the top with a different sort selected. Use an interactive PowerShell console.

```powershell
& .\target\phase11d2-desktop\debug\jarvis.exe assistant --allow-system-details --allow-ui-inspection --allow-ui-control --allow-window-vision
```

Confirm GPT-6.2 Sol Medium at startup. Ask once “In UniLauncher, inspect the library and use one screenshot to describe the current view. Expand Sort, select Most Time Played and verify it. Read the first sorted page, scroll down one page, then list the titles across both sorted pages without duplicates. Report anything you couldn't verify.”

Approve inspection of that window only, then review capture and transmission separately. Check each exact action preview. Verify the actual sort, changed scroll position, receipts and titles against the two sorted views. Record the reported usage and any precise stop reason. An expansion alone is incomplete. If UniLauncher does not expose the menu items or a scroll pattern inside the approved window, stop and record the limitation. Finish with `/revoke-all`.

## Chrome reconnect after a Windows rebuild

Windows MSVC desktop build, executable help, formatting and all-target Clippy with warnings denied (default and desktop) passed. The desktop routine suite passed 569 tests with 0 failures and 35 ignored. Focused Chrome, browser and permission tests passed 45 with 4 ignored. Frontend passed 103 and extension tests passed 13.

A disposable Windows subprocess test kept the original relay alive during executable replacement and repeated reopen attempts. Tests reject mismatched process identity, creation time, paths and corrupted records. A separate staging check ran six consecutive updates against one live test process. These checks use synthetic traffic. No personal Chrome tabs were accessed.

For live acceptance, pair once at the stable path with reconnect selected. Keep that Chrome profile open, quit the GUI, stage the next build as described in the README and launch it there. Confirm Settings connects without a new code and tab access still requires approval. Disconnect and confirm the next launch stays disconnected. A Chrome exit or extension reload ends the session.

## Phases 15A–15C

Live checks are deferred by the owner. With Chrome disconnected, save a disposable notebook entry, explicitly enable recall and check it from Quick Ask. Close the notebook and check a fresh conversation. Request a mixed CPU and memory plan, check the task checklist and save its procedure. Inspect it in Skills before enabling, then edit or roll back and verify that it becomes disabled. Checkpoint a disposable read-only plan only if the slot is free. Verify a historical first step on resume. Confirm a multi-step Guide request waits for separate review after the first action.

## Phases 15D–15F

### Local measurements

The mock desktop task request deferred 2,063 serialized schema bytes before the first task. This number excludes surrounding instructions. The full drawing schema stays available without a discovery round. Six synthetic user/assistant exchanges with long Unicode answers occupied 25,105 JSON bytes in full and 12,105 with four marked excerpts. The last two exchanges and all six user messages matched exactly. These fixture sizes measure JSON bytes. Live token and latency comparisons remain pending.

### Owner checks for later

1. In a fresh desktop conversation ask “Check my memory and storage and summarize the readings.” Inspect Usage and Activity, then ask “What completed?” Check the task record. An older answer excerpt may omit details. Reconsult the original reply for exact wording.
2. In Calculator, open the configured Desktop ink shortcut and choose Guide this app. Approve inspection. Press a digit yourself and choose **What changed?** Look for the new display label. Try **Find a control** with the full accessible label of a unique key, such as **Seven** on English Calculator. It should highlight without pressing it. Use **Review action** separately to test native control if desired.
3. Leave Chrome connected with productivity enabled and open **Tools → Automation**. Review all existing authorizations before starting the runner. Create a disposable one-time reminder several minutes ahead, save disabled and check that it has no active approval. Review the exact time, approve and start **Run approved schedules** only if every enabled entry is safe to run. Keep the app open and idle. Check the local inbox and last result. Confirm Settings still shows Chrome connected. A Windows banner also depends on notification settings. No schedule was enabled on the owner's account during automated verification.

### Windows results for 15D–15F

Both Windows MSVC builds, CLI help, Rust formatting, and all-target Clippy with warnings denied passed. The default routine suite passed 483 tests with 0 failures and 35 ignored. The desktop suite passed 577 with 0 failures and 35 ignored. Focused checks passed 83 with 0 failures and 5 ignored. These sets overlap. Rust verification used a disposable copy outside the protected worktree path with matching build inputs. All 106 frontend tests and 13 Chrome extension tests passed. TypeScript and Vite built successfully with existing module directive and bundle size warnings.

After quitting the previous desktop app normally, the verified build opened at the stable Windows path with all nine launch flags. Settings showed Chrome connected without another pairing code while the existing relay remained alive. Quick Ask showed Ctrl+Alt+Space. This verifies reconnect across this GUI update only. No personal tab reads, authenticated inference, live guide actions or schedule runs were tested. Owner acceptance remains pending.

### 15F follow-up — local schedules with Chrome connected

The original pairing behavior stopped a running schedule in the disposable Windows pipe test. Two GUI regressions also reproduced the editor and launch-gate problems. After the change, 6 focused Windows tests passed, including a running scheduler across pairing, rejection of a stale review, stop and restart while paired, single inbox delivery, cancellation and continued Calendar isolation. Extension tests passed 13/13 and frontend tests passed 107/107. TypeScript, Vite (existing bundle warnings), Rust formatting, all-target desktop Clippy with warnings denied, Windows MSVC desktop build and GUI help passed.

An initial full run in Windows Temp had 68 failures because fixtures were under protected AppData. The unchanged serial suite in a hash-verified disposable directory under target passed **578 tests, 0 failed, 35 ignored** (573 unit and 5 integration passed). Filesystem protections stayed in force. The rebuilt app reconnected over the existing live Chrome relay without a code. Tools showed Chrome connected and New schedule available together. No user schedule was created or run. Actual reminder delivery and Windows banners remain owner checks.

### Google Calendar with Chrome connected

Windows MSVC, offline locked builds, serial Rust tests in a hash-checked disposable copy. Nine focused checks passed with a local paired pipe, mock model and Google fixtures. They cover the empty handoff, rejection of mixed calls, exclusion of browser history and Calendar replies, blocked task delegation, read approval, denied and approved write previews, scope gates, revoked and replaced connections, and local schedules. The mock server returned 403 after an approved dispatch. No live events were written.

The default suite passed 483 tests with 0 failures and 35 ignored. One earlier Windows access-denied error during a temporary skill install passed alone and on the full rerun unchanged. The desktop suite passed 580 tests with 0 failures and 35 ignored (575 unit and 5 integration). Both all-target Clippy configurations passed with warnings denied. Formatting, Windows desktop build, GUI help, TypeScript, Vite (existing bundle-size warnings), 109 frontend tests including Quick Ask event targeting and 13 Chrome extension tests passed.

In the running app, Settings showed Chrome connected, Quick Ask enabled, Google connected and Calendar write consent on file. This confirms local setup only. For live acceptance, leave Chrome connected. Ask “What's on my Google Calendar tomorrow?” in chat, then use Quick Ask to propose an event at a specific time and decline its exact confirmation in the main window. Check that Chrome still works. No authenticated Calendar query or event change ran during verification.

### Gmail while Chrome stays connected

The paired desktop catalogue previously allowed only Calendar. A direct typed request can now enter an isolated Gmail turn. Ten focused Windows tests passed, including mixed and nonempty handoff rejection, a mock Gmail search, exclusion of browser context, blocked task delegation and Calendar calls, exact send denial, injected BCC rejection, stale authorization, Quick Ask restrictions and loopback Google consent with and without previous Calendar write consent. Mock account mismatch left saved scopes unchanged. Chrome extension tests passed 13/13. Frontend tests passed 110/110. TypeScript and Vite passed with existing bundle-size warnings.

For owner acceptance, keep Chrome connected. Ask in chat “Show my three latest unread Gmail messages.” Review the read prompt. If needed, authorize compose in Settings using the same Google account. In Quick Ask, request a draft to yourself with a harmless subject and body. Review the exact action and decline it to test denial. Confirm Chrome stays connected and Calendar still works in a separate request. No authenticated Google reads or mutations were used in automated tests.

Windows offline locked verification used serial tests and a disposable source copy with 276 matching non-documentation and built frontend files. Rust formatting, both all-target Clippy configurations with warnings denied, both builds and GUI help passed. Default Rust passed 483 with 0 failures and 35 ignored. Desktop Rust passed 582 with 0 failures and 35 ignored (577 unit, 5 integration). On the first desktop run a mixed folder checkpoint returned Failed and a temporary skill install returned Windows error 5. Both passed separately and on the unchanged full rerun. The cause was not established.

The staged app launched with all nine supported capability flags. Chrome automatically reconnected, Quick Ask showed Ctrl+Alt+Space and Settings reported Google connected with Calendar writes and Gmail reads available. The separate compose button was visible and left untouched. Live inbox, compose consent and delivery remain owner checks.

## Desktop Exa key setup

Windows GUI tests used synthetic keys, isolated Windows DPAPI stores, mock search and page responses, and simulated local decisions. The 22 focused Rust checks passed. They cover saving and loading after reopening the store, session overrides, environment fallback, failed replacement under lock, corruption, foreign records, clearing both keys, the web launch gate, immediate search use, Brave selection, independent Gemini storage, and approval denial before transport. Reflected test keys were withheld from page and search results, approval previews, traces, mock model requests and conversation history. Quick Ask cannot dispatch key management. Frontend 112/112, including masked submissions, clearing the field, source changes, errors, the Public web shortcut and Quick Ask duplicate prevention. Chrome extension 13/13. TypeScript and Vite passed with the existing large-chunk advisory.

**Owner check, requires an Exa account.** Start the staged desktop build with `--allow-web`. In Settings → Access & providers → Web search · Exa choose Save securely. Confirm the field clears and the source says Securely saved. Saving alone should leave Chrome and web mode unchanged. If Brave is configured, keep it selected unless you want to change the provider in the existing web configuration. For Exa, disconnect paired Chrome first, select Open Public web → Enable public web, then ask “What’s the weather in Toronto, Canada right now? Search the public web and cite your source.” Review each requested search and page. An approved Exa request may spend credits. Check the provider result in Settings. Quit and reopen with the same flags. Confirm Securely saved without re-entering the key. Web access still needs opt-in. No authenticated Exa acceptance is implied by these automated checks.
