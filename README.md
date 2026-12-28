# J.A.R.V.I.S.

**Pilot on Windows** — Press **Ctrl+Alt+P** over an app and type or dictate one request, such as “Open a new tab” in Chrome. ChatGPT interprets the prompt. Chrome uses the paired extension by default. In Pilot, ask "Use my mouse to open a new tab" to review a real cursor move and one left click instead. Chrome must still be paired. The cursor stays over the clicked spot. Hold the orb to interrupt and draft a correction. **Ctrl+Alt+Shift+P** stops later dispatches. See the [Pilot walkthrough](docs/guidance.md#pilot-on-windows).

**Local combined desktop experiment.** Open the [integration matrix and Windows walkthrough](docs/combined-desktop.md) for the staged launch, tested combinations and browser mode boundaries. Existing examples below also cover older standalone builds.

### Charts and local exports

In a finished chat, task result, Quick Ask or Pilot reply, choose **Show chart** beneath a plain numeric Markdown table. Use a category or timestamp in the first column, one named numeric series per remaining column and empty cells for gaps. Put units in the headers. Tables with prose or rich formatting stay as tables.

- Change between bars and lines, toggle series in the legend and zoom or move the visible range. **View data** always shows the full dataset.
- **Export → Save chart as PNG** keeps the current theme, view and visible series. **Save data as CSV** includes every row and series, including hidden values. Choose the destination in Save As. The app reports success after the writer closes.
- Structured responses can also use a fenced `chart` block. For example, the following draws a line with a gap.

```chart
{"type":"line","title":"Daily output","x":"Day","y":"Energy","labels":["Mon","Tue","Wed"],"series":[{"name":"Roof","unit":"kWh","values":[4.25,null,6]}],"partial":true,"source":"Example readings"}
```

For `scatter` or `function`, omit `labels` and supply `points` such as `[[1,2],[2,null],[3,4]]` instead of `values`. Functions use supplied samples. No expressions run. Source and coverage notes describe the response and carry no independent verification.

In **Settings** and **Tools**, choose a section or scroll the right pane directly. Wheel, touch and keyboard navigation can interrupt a jump. Either Windows reduced motion or **Appearance → Reduce motion** makes jumps immediate.

### Recording review and 3D exports (experimental desktop)

Attach one MP4 or WebM (up to three minutes) in the main chat. The preview is local. Type an optional question and choose how to share it.

- **Send video + audio to Gemini** sends the complete file up to 64 MiB, including audio and embedded metadata, to Google with your question. Use Settings → Gemini Live to configure a Google AI Studio key. This separate Gemini 3.8 Flash request may incur API charges. It requests two visual samples per second across the recording and the available audio. Very short visual events can be missed. [Google's video processing guide](https://ai.google.dev/gemini-api/docs/video-understanding) describes how sampling works.
- **Frames only** lets you review up to three stills and remove any private ones. The ordinary Send button shares only the selected JPEGs, timestamps and question with ChatGPT. This option works up to 128 MiB. Removing a frame disables full-file sharing for that draft. Discard clears the attachment.

The main conversation keeps its selected model. Full-video reviews are standalone and cannot trigger tools. Attach a clip again for a new video question.

In a 3D explanation, choose **Export**, choose a format and click **Save**. PNG captures the current canvas. WebM records six silent seconds while playback is running. Model JSON preserves all stages for **Settings → Visual lessons → Open saved 3D model**. These are local downloads. Keep the viewer visible while recording.

### Cinematic glass orb experiment

On Home, move toward the glass face, then click it or press Enter or Space to focus the prompt. The light follows the prompt outline. Settings → Appearance → Preview orb plays simulated states offline. Select Done to return. Reduced motion keeps the controls and static state cues.

With **Hold orb to talk with Gemini Live** enabled, hold still for 450 ms and wait for **listening** before speaking. Audio goes to Gemini Live. Release to finish. Escape or dragging away cancels the hold. Releasing during connection leaves the microphone unarmed. Use Stop voice to end the session. The existing microphone button still works. Gemini Live works while Chrome stays paired. With `gemini-4-live` and Chrome connected, try “Delegate a task to check CPU and memory and summarize the readings.” Review the instruction on screen and choose **Approve once** or **Deny**. Each new task or revision needs a fresh decision. Native ChatGPT can reason, calculate and check time, CPU, memory, uptime and battery. Gemini receives the result. Ask for the status, result or cancellation during the same voice session. Use typed chat for Chrome or desktop actions and Files for folder reviews. Other Live models keep their conversation-only behavior.

### Interaction preview

Open **Settings → Appearance → Preview interactions**. These examples use built-in data and local controls. Try Quick Ask, scroll up during Streaming and select Jump to latest, finish or cancel Tasks demo, simulate an approval or denial, interrupt a connection, or edit the Tuesday lab to start at 10:00. No example connects to a provider, opens a microphone, reads an account or authorizes a task. **Done** returns to Settings. **Preview orb** remains separate.

In the main app, keyboard focus and clicking the orb light the prompt. Send changes to Cancel during work. The traveling check is reserved for a live worker completion with verified steps. A permission decision alone cannot produce it. The notebook and single session transcript retain their existing controls. There is no conversation archive or Undo service.

### Quick Ask and supervised Windows control

Press **Ctrl+Alt+Space** with one restored Calculator open. Type “Show me how to calculate 172 times 48.” Or choose the microphone, speak after **Listening**, finish and check the Gemini Live draft before sending it. Native ChatGPT can propose opening a local guide. Check the exact target before allowing inspection. Keep the keypad visible for guidance.

To change from guidance to an action, enter or dictate “Do it for me” in the guide and choose **Review action**. Only the separate approval for the exact sequence can authorize dispatch. Review the Calculator display independently. No mouse or keyboard fallback. Control is off by default.

```powershell
.\target\debug\jarvis.exe gui --allow-system-details --allow-ui-inspection --allow-ui-control --allow-window-vision
```

See [the experimental build walkthrough and source comparison](docs/guidance.md#try-this-build) and [verification](docs/verification.md). Use the executable built with the desktop feature.

### Experimental Windows guidance and lessons

Use the drawing shortcut in Settings (default **Ctrl+Alt+D**) over another app. **Circle & explain** lets you loop around material, review the exact rectangle, then choose **Send & draw**. Approve transmission separately. J.A.R.V.I.S. can draw and explain directly over the selection. Chrome can stay paired for **Guide this app**, **Ask about control** and **Circle & explain**. Choose **Guide this app** before drawing to get directions from accessible controls. Finish the current browser task first and close the guide to resume browser commands. The pencil in the title bar is for manual drawing. **Ctrl+Alt+Space** remains Quick Ask. Try **Settings → Visual explanations** for offline models, adjustable math, practice, quizzes and maps. See the [Windows walkthrough, privacy boundaries and limits](docs/guidance.md).

J.A.R.V.I.S. is a Windows-first assistant written in Rust. Use the terminal for conversation and tool-assisted work, or Gemini Live for push-to-talk. Native ChatGPT handles general reasoning and tool selection. The official Codex CLI can handle separate software-engineering tasks.

The project is in public-release preparation. See [verification](docs/verification.md) for the tested baseline and [distribution requirements](docs/distribution.md) before enabling a provider for other users.

## Capabilities

### Windows desktop preview

Use Windows with the MSVC Rust toolchain, WebView2, Node 22.12+ and npm. Build the local frontend before compiling the optional desktop feature. The default CLI build does not need Node.

```powershell
npm ci --prefix desktop --ignore-scripts --no-audit --no-fund
npm --prefix desktop run build
cargo build --locked --features desktop --target-dir target/phase13f
# Quit the GUI first. PowerShell 7 stages the build at one path across Git worktrees.
$desktop = & .\desktop\stage-windows.ps1 -Executable .\target\phase13f\debug\jarvis.exe
& $desktop gui --allow-system-details --allow-folder-metadata
```

For [native desktop control](docs/guidance.md#desktop-control-and-takeover), add `--allow-system-details --allow-ui-inspection --allow-ui-control` to `gui`. Window vision is optional and has separate capture and transmission confirmations. With Public web off and any pending Chrome pairing finished, ask in the main chat, “Use Calculator to calculate 172 times 48 and verify the result.” Check the exact window and action before approving. Once execution starts, move the mouse or press any key to stop further commands. Check the receipt before making a fresh request.

Run `gui` alone for basic access. Analyze system uses the first flag. Work with files requires both flags and a separate task-specific local approval. Both cards run locally. Use the existing CLI provider setup for authenticated chat. For Gemini Live, enter the Google AI Studio API key under **Settings → Gemini Live**. **Save securely** stores it with Windows DPAPI for the current Windows user under `%LOCALAPPDATA%\Jarvis\gemini`. **Forget saved key** removes the local record. **Use for session** keeps the key in memory until exit. The GUI uses an explicit session key first, followed by the saved key and then `GEMINI_API_KEY`. The CLI still uses its environment variable. Click the microphone, wait for Ready, then use Talk and Finish. A Google Workspace connection does not supply the Gemini key. See [desktop checks](docs/verification.md#phase-14-desktop-preview) for acceptance and limitations.

### Timetable to Calendar

Use **Home → Drop timetable** or click it to select one PNG, JPEG or WebP (up to 2 MiB). This sends the screenshot to the selected native ChatGPT vision model. Dropping elsewhere still attaches images to chat. No typed prompt is needed. You can review the result without Google.

Choose `primary` or paste an owned calendar's ID from Google Calendar settings. Set the inclusive term dates, time zone, weekly or alternating schedule and popup reminder. For alternating weeks, specify the Monday starting Week A. Edit the weekly rows, confirm highlighted uncertainties, exclude individual meeting dates and override reminders. **Check schedule** validates the dates and displays counts and first reminder times. **Save preferences** stores only the destination and scheduling defaults locally. Change them on the next import.

Use **Settings → Google Calendar** to connect or enable writes. **Check Calendar** looks for duplicates, conflicts and changes to earlier imports. **Review & save** asks for exact approval of the proposed private events. The app skips the entire class if a meeting conflicts or already exists. It never edits or deletes earlier events. Review the separate verified, skipped, failed and uncertain results. If an outcome is uncertain, check Google before retrying.

Chrome can stay connected for the full timetable workflow. After pairing, choose **Check Calendar** or **Review & save** in the timetable preview. While paired, the app waits for this click even if automatic review is enabled. A connection change never submits the batch.

For one-drop review, save **Check Calendar and open approval after a clear drop** and separately approve **Allow Calendar reads this session** in Settings. This read policy also applies to ordinary chat and may share selected entries with ChatGPT. It expires at exit or revocation. Without it, each check asks for read access. Write approval remains mandatory. [Owner walkthrough](docs/verification.md#timetable-to-calendar).

Open **Skills** from the sidebar or **Settings → Manage skills**. Choose a bundled example or select **Import SKILL.md** and pick the manifest inside a local skill folder. Review the manifest and its resources, then choose **Install disabled**. Enable it separately for future requests. Enabled descriptions and selected instructions may be sent to native ChatGPT. Skills cannot grant permissions.

Use **Tools** to sign in to ChatGPT, switch profiles, inspect runtime grants, manage worker checkpoints, test notifications, and review automation and memory. Signing in or switching profiles starts a new conversation. Browsing the CLI memory store requires memory to be enabled in the configuration. The separate [personal notebook](#desktop-continuity-skills-and-recovery) opens on demand for a signed-in ChatGPT profile. The GUI shows saved automation and inbox items. Creating schedules and importing memory archives still use the CLI.

The Vite frontend uses TypeScript, Tailwind CSS and shadcn aliases. The reusable sidebar lives in `desktop/src/components/ui/sidebar.tsx`, where `@/components/ui` resolves. The app owns its pages and local actions. Shared styles live in `desktop/src/style.css`. The existing `desktop/components.json` configures the shadcn CLI. For a fresh Vite project, install Tailwind with `npm install tailwindcss @tailwindcss/vite`, configure the Vite plugin and `@/*` alias, then run `npx shadcn@latest init` from the frontend directory. This checkout already has those settings. Running init again can replace theme styles.

For image analysis, use the paperclip, drop images into the workspace, or paste a screenshot into the prompt. You can send up to three PNG, JPEG or WebP images, 2 MiB each and 4 MiB total. Each image must fit within 4096 pixels per side and 8 megapixels. Review the thumbnails before sending to native ChatGPT. The configured model and account must admit image inputs. Gemini Live remains the voice session. Click a previously submitted thumbnail to explicitly attach it again when a follow-up needs the original pixels.

For Google Calendar, launch with `gui --allow-google` for reads or add `--allow-google-writes` for changes. Open **Settings → Google Calendar → Connect Google**. If prompted, choose the [Google Cloud Desktop OAuth client JSON](#google-workspace) in the Windows file picker. Complete consent in your browser and return to the app. Settings refreshes automatically and the next message uses the new permissions. If already connected for reads, **Enable Calendar writes** requires the same account. The button requests Gmail and Calendar reads, plus owned-event access when writes are enabled. It preserves existing Gmail write consent without requesting new Gmail writes. Review the exact action, account, times, time zone and notifications before approving any changes.

**Visual explanations** — In desktop chat or Quick Ask, try “Draw the water cycle and explain each stage.” A standalone visual reply opens a rounded floating window. Two strokes trace its frame in the selected theme unless motion is reduced. Drag the heading to move it, double-click to maximize or restore, and use the top-right controls to minimize or close it. Sketches build the subject in two to six stages using animated ink, shaded outlines, curves, arrows and labels. You can also request a flowchart or cycle chart. Choose a stage or use Play, Pause and Replay. Read aloud appears when WebView2 reports a local English voice. Reopen a diagram from its chat reply without another model request.

**Settings → Visual explanations** contains offline previews. Try “Show a rotating 3D methane molecule”, “Draw the Pythagorean theorem with equations”, “Make a click tutorial about reflection”, “Quiz me on space”, or “Make a mind map of energy”. Drag a model or use arrow keys. The equation renderer supports Unicode, simple fractions and powers. Check generated content for accuracy.

**Desktop ink** opens from the header pencil. Draw, highlight or drag arrows on the current monitor. Use Target to mark locations in order, then Guide to step through them. The overlay receives the clicks and does not operate or record the apps underneath. Move the toolbar with the up/down button. Esc closes the overlay and discards its strokes.

**Circle & Ask** works with one screenshot. Use Win+Shift+S on non-sensitive content, paste it into the prompt, select Circle & Ask, then drag across the desired region. Use circled area replaces the draft attachment. Cancel keeps the original attachment. Check the preview and question before sending to ChatGPT. No automatic desktop capture.

**Custom 3D models** — Ask in desktop chat or Quick Ask, for example “Explain how a jet engine works in a detailed 3D cutaway. Show the compressor and turbine in separate stages.” ChatGPT specifies the actual parts, profiles and vertices in its drawing reply. Drag to orbit, scroll to zoom, and click a part or choose it from the list to inspect it alone. Select All parts to restore the scene. Reset camera restores the framing. Pause rotation stops the automatic orbit. The detailed viewer requires WebGL 2. Generated illustrations are approximate and cannot guarantee anatomical or engineering accuracy.

Settings examples, including the jet cutaway, are hand-authored offline fixtures. Chat drawings use model-proposed coordinates and captions, so positions, scale and labels can be inaccurate. Rust validates the drawing structure and limits. It cannot see or mark other applications, authorize tools, or run model code. Image attachments and live voice input use separate paths. The diagram window stays on top until closed.

### Assistant features

| Area | Current behavior |
| --- | --- |
| Typed assistant | Conversation, task delegation, task status, cancellation and results. |
| Voice | Push-to-talk audio with Gemini Live. Supported model and account configurations can delegate to native ChatGPT or Codex. |
| Local tools | Bounded Windows inspection, explicitly approved file and document reads, and optional local memory, skills, goals and reminders. |
| Application UI | Opt-in accessibility metadata for an approved window, separately confirmed UI actions and separately approved screenshot capture and vision. |
| Storage and file management | Bounded storage surveys, optional Everything search, approved file plans, Recycle Bin inventory and native notifications. Permanent deletion requires a separate opt-in and exact confirmation. |
| Public research | Opt-in Exa or Brave Search and bounded page reads. Experimental Chrome research uses an isolated, approved session. |
| Existing Chrome tabs | Pair an extension in a chosen profile to compare approved pages, follow links, use supported forms and save confirmed PDF links. [Setup and limits](#pair-an-existing-chrome-session). |
| Google Workspace | Opt-in Gmail and Calendar reads, draft saves and revisions, exact-confirmed delivery and supported owned-event changes. Workspace access is for foreground test setups while distribution review is open. |

Rust owns the task queue, cancellation, tool arguments and permission checks. Providers can propose a tool call. The local registry validates the arguments and the permission broker checks the live grant before execution. Consequential actions use a preview bound to the exact operation and target. See the [architecture](docs/architecture.md) for the provider and tool boundaries.

## Windows setup

Install [stable Rust with rustup](https://rustup.rs/) and [Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the **Desktop development with C++** workload and a Windows SDK. The verified build uses the Windows x64 MSVC toolchain. Use an interactive PowerShell or Windows Terminal session for typing, approvals and audio. A microphone and speakers are required only for voice. The official Codex CLI, Chrome and Python with `pypdf` are optional and needed only for their corresponding workflows.

From the repository root, run the following commands.

```powershell
rustup show
cargo build --locked
$jarvis = (Resolve-Path -LiteralPath '.\target\debug\jarvis.exe').Path
& $jarvis --help
```

The first build needs access to the configured Cargo registry. With dependencies already cached, use `cargo build --offline --locked`. Verification uses Windows 11 x64 with the MSVC stable toolchain. Earlier Windows versions and other architectures have yet to be verified.

## Authentication and usage

### Native ChatGPT

Use the system-browser Sign in with ChatGPT flow with an eligible account. The native assistant uses the user's authorized ChatGPT plan and available model catalog. It keeps its own Windows DPAPI-protected credentials.

```powershell
& $jarvis chatgpt login
& $jarvis chatgpt models
& $jarvis assistant
```

Try “Give me three ways to break down a large refactoring task.” In the assistant, use `/help`, `/status`, `/cancel` or `/exit`. Use `chatgpt logout` to clear the active local tokens and attempt remote revocation. Use ChatGPT settings to disconnect the app. The native provider supports the documented plan-access flow and has no API-key fallback. [Sign in with ChatGPT](https://developers.openai.com/siwc/token-sharing-open-source)

For read-only application inspection, start `& $jarvis assistant --allow-system-details --allow-ui-inspection` and ask about a non-sensitive window. The local prompt identifies the window and explains what control metadata can go to ChatGPT. See [Calculator acceptance](docs/verification.md#phase-11a-owner-acceptance).

Add `--allow-ui-control` for supported native accessibility actions. Review the selected application, controls, order and any replacement text before each local confirmation. Never use this mode for credentials. See the [Calculator interaction walkthrough](docs/verification.md#phase-11b-calculator-acceptance).

For a visual description of one non-sensitive application window, use a separate read-only console session.

```powershell
& $jarvis assistant --allow-system-details --allow-ui-inspection --allow-window-vision
```

Ask “Take one screenshot of Scientific Calculator and describe its visible controls and display.” Check the process and window before approving inspection. Control labels may already go to ChatGPT at this stage. Each screenshot requires a local capture decision and a second decision to transmit the captured image to OpenAI. Denying transmission discards the image. Use `/cancel` or `/revoke-all` to stop further work. Already sent data cannot be recalled.

Keep credentials, sensitive tabs and personal information out of the selected window. App and password screening is incomplete. Screenshots stay in memory locally. Image support depends on the selected model and account. The model can misread text and charts. Add `--allow-ui-control` explicitly to use vision alongside separately approved actions in the same foreground workflow. For menus that close when focus moves to the console, add `--window-capture-delay 5` and open the menu manually after capture approval. See the [UniLauncher walkthrough](docs/verification.md#phase-11d2-owner-acceptance).

The default eight model rounds include image analysis. A verified expansion, selection and scroll can each earn one additional round, up to eleven in total by default. Set `desktop_progress_turns = 0` under `[agent]` to disable these extra rounds. Every action still needs its own approval. Check the receipts and any outstanding actions before continuing a partial workflow.

### Codex

Install the [official Codex CLI](https://github.com/openai/codex#quickstart), keep it on PATH or set `JARVIS_CODEX` to its executable path, and sign in through Codex.

```powershell
codex login
& $jarvis chat
```

Codex authentication and model preferences are separate. Delegated Codex tasks use read-only sessions and do not inherit native runtime grants.

### Gemini Live

Use your Gemini API project only where the [Gemini terms](https://aistudio.google.com/docs/terms) permit the deployment. The Live model and account determine availability, quota and billing. Check the current [Live API documentation](https://aistudio.google.com/docs/live-api) before using voice.

```powershell
& $jarvis voice --check-audio
$key = Read-Host 'Gemini API key' -AsSecureString
$env:GEMINI_API_KEY = [System.Net.NetworkCredential]::new('', $key).Password
Remove-Variable key
try { & $jarvis voice --no-delegation }
finally { Remove-Item Env:GEMINI_API_KEY -ErrorAction SilentlyContinue }
```

When the console displays **Ready**, hold Space to record and release it to send. Esc cancels recording or silences playback. Ctrl+C ends the session. The project sends recorded audio to Google. A compatible audio-output Live model can be selected with `voice --model MODEL_ID` or `GEMINI_LIVE_MODEL`.

### Google Workspace

Use an independently configured Google Cloud project and a test account. Review the [Workspace distribution conditions](docs/distribution.md#google-workspace) first. Enable Gmail and Calendar APIs, set up the consent screen and test users as applicable, and create a **Desktop app** OAuth client. Keep its JSON outside the checkout. Google sign-in is separate from native ChatGPT sign-in.

```powershell
$client = Read-Host 'Path to your Google Desktop OAuth client JSON'
& $jarvis google login --client $client
& $jarvis assistant --allow-google
```

Ask “Summarize two recent unread messages” or “Find two free 30-minute slots tomorrow afternoon in America/New_York.” For a disposable Gmail draft test, grant Gmail write scope with `google login --client $client --gmail-write` and start `assistant --allow-google --allow-google-writes`. Request a draft, then ask “Make that draft shorter. Keep the recipient and subject. Do not send it.” Calendar writes require their own `--calendar-write` login consent. Use `google logout` to disconnect locally and attempt Google revocation.

### Public web search

**Desktop.** Launch with `gui --allow-web`. In **Settings → Access & providers → Web search · Exa**, enter your key in the masked field. Choose **Save securely** to protect it for your Windows user or **Use for session** for this run. The next approved Exa search uses the new key immediately. A session key overrides a saved key, which takes precedence over `EXA_API_KEY`. **Forget saved key** removes both desktop keys and leaves the environment untouched. Replace or forget an unreadable record before relying on the environment.

Choose **Open Public web** and then **Enable public web** in Tools. If you use Chrome, finish pairing first. Chrome can stay connected while Public web is on. Request a public search separately from actions in Chrome. Saving a key sends no query and changes neither web mode nor the configured provider. Only an approved, successful Exa request verifies the key. When Brave is selected, searches still use Brave. Opening a public URL needs approval but no search key.

**CLI.** Supply your own `EXA_API_KEY` or `BRAVE_SEARCH_API_KEY` in the process environment. Set `[web].search_provider` to `"exa"` or `"brave"` and run `& $jarvis assistant --allow-web`. Ask for a public topic and review the exact query before approving. The selected provider receives the query. See [search provider terms](docs/distribution.md#web-search).

### Pair an existing Chrome session

**Search or open from New Tab.** With paired Chrome extension 1.2.0, try **Pilot** over Chrome and ask “Open a new tab.” Review the last-focused normal window action in the main app. No destination or page inspection is needed. For research, ask “Search Chrome for this week's technology news and open one article after verifying its date.” For a known destination, ask “Open https://example.org/ in a new tab and verify the heading.” Neither needs the contents of the current tab. Aether, Chrome pages and other extension pages remain excluded. Review the exact Google search terms or public HTTPS URL before opening. Reading the new page requires tab and origin access. Google receives approved searches in the connected normal Chrome profile.

To upgrade, open `chrome://extensions` and check **J.A.R.V.I.S. paired Chrome**. Use Reload if it was loaded from this checkout's updated `chrome-extension` directory. For an older checkout, load this directory with **Load unpacked**. Verify version **1.2.0** and pair again after changing the extension. The Ratings helper is separate and unchanged. A blocked or unfinished Chrome task is marked **partial** with verified and outstanding steps. Check the actual page before starting another request.

For Phase 12.2, see the [consolidated desktop, storage and Chrome acceptance procedure](docs/verification.md#phase-122-owner-acceptance) for the new executable and registration command.

**Optional Incognito questionnaires.** Keep the paired extension out of Incognito. Reload the updated `chrome-extension` in `chrome://extensions`, then load `chrome-ratings` separately with **Load unpacked**. Enable **Allow in Incognito** only on **J.A.R.V.I.S. Ratings** and pin it. Connect the ordinary paired Chrome extension from J.A.R.V.I.S. Settings. Ask “Prepare Good for every unanswered rating on my Incognito questionnaire.” Approve the request, then open Ratings on that form within two minutes. Read the question list before selecting the button. Review the result and submit manually. A site may autosave changes immediately.

Only visible, unambiguous, unanswered rating groups in the top HTTPS document are supported. The helper matches the exact scale label, including the distinction between Good and Very Good. It skips unsupported widgets and existing answers. No typing, Next, Submit or general private tab access. For more pages, review each independently. The desktop reports preparation only. Check the popup and form for actual results, especially if a page changes mid-operation.

This optional Windows mode uses a local Manifest V3 extension in one ordinary Chrome profile. The manifest requires Chrome 116 or later. Use an up-to-date Chrome installation where local extensions and native messaging are permitted. The extension requests access to HTTPS sites, scripting, native messaging and downloads. Review the [extension source](chrome-extension/) before loading it. Use only a trusted checkout and binary. For separate public research, the existing `assistant --experimental-browser` still launches a disposable profile.

**Desktop and Quick Ask** — If needed, load the extension once as described in step 2 below. In the app, select **Settings → Google Chrome → Connect Chrome**. This registers the current executable for your Windows account. Copy the private code only into **J.A.R.V.I.S. paired Chrome** and click **Pair** within two minutes. Wait for **Connected**, then ask in chat or press **Ctrl+Alt+Space**. For example, ask “Which Chrome tabs are open?” The first permission covers titles, origins and focus for eligible HTTPS tabs in the profile. Close sensitive pages first. Review each request in the main window.

To reconnect after quitting the desktop app, select **Reconnect when I reopen J.A.R.V.I.S. while Chrome stays open** before clicking **Connect Chrome**. Pair once and keep that Chrome profile open. Always launch the staged executable at `target\desktop-live\jarvis.exe` under the primary checkout, including after rebuilding in another worktree. Pin that executable if you use the taskbar. The extension keeps a local relay running while the app is closed. On update, quit the GUI, stage the new build using the [desktop build steps](#windows-desktop-preview) and reopen the stable path. No extension reload is needed for app-only updates.

**Switch between builds on Windows.** In PowerShell 7, run `& .\desktop\stage-windows.ps1 -Executable "C:\path\to\verified\jarvis.exe" -SaveShortcut "Pilot"` once per verified build, using a different name for each one. Keep the helper worktree and the original binaries in place. Quit the current GUI, leave Chrome open, then double-click the desired **JARVIS - …** shortcut in the primary checkout’s `target\desktop-live` folder. Each shortcut checks the saved build digest, installs that image at the same path and launches it with the supported desktop preview options. After rebuilding, verify the new image and refresh that shortcut with the same command. For a direct switch use `-Launch` instead of `-SaveShortcut "Pilot"`.

A move from an older build folder to this stable path requires one new pairing. If the extension still says **Paired** with the old build, click **Disconnect** there once before requesting the new code. Closing Chrome, reloading the extension, disconnecting or revoking requires fresh pairing. Reconnecting restores only the bridge. Each launch requires fresh tab permissions and exact action approvals.

**Google Calendar** can run while Chrome stays paired. Use **Settings → Google Calendar** to connect or enable writes. Then ask in chat or Quick Ask, for example “What's on my Google Calendar tomorrow?” Give the details in a separate message. Calendar receives no tab contents. Reads follow your current access policy and each change needs approval in the main window.

**Gmail** works in chat and Quick Ask while Chrome stays connected. Ask “Show my three latest unread Gmail messages.” Connect Google in Settings if needed. For drafts and delivery, use **Settings → Gmail → Enable Gmail drafts and sending** and choose the same account. This optional step requests Gmail compose access while preserving existing Calendar consent. Review the exact recipients and message before approving delivery in the main window. Ask about mail, Calendar and browser tabs in separate messages.

**Disconnect Chrome** cancels active work, ends tab grants and restores regular chat with its original context. While connected, use **Files → Review folder** for a local inventory or type a request with one absolute folder path. Both require folder metadata and system details at launch plus approval for that folder. Chrome grants cannot authorize folder reads or desktop actions. After an explicit disconnect the host registration stays in place and pairing needs a new code. Only one host executable can be registered per user. If switching to another CLI build, register that executable first.

**Terminal setup**

1. Build and register the host once from the project root in PowerShell as your normal Windows user.

   ```powershell
   cargo build --locked
   if ($LASTEXITCODE -eq 0) { & .\chrome-extension\register.ps1 }
   ```

   The script writes the host manifest to `%LOCALAPPDATA%\Jarvis\ChromeHost` and sets the current user's Chrome native host registration for `org.jarvis.paired`. Register again if you move the executable. Both the terminal and Chrome must use the same executable path. Use `-Executable` to specify another build.
2. In the chosen profile open `chrome://extensions`. If permitted, enable Developer mode, choose **Load unpacked** and select the repository's `chrome-extension` folder. Pin **J.A.R.V.I.S. paired Chrome**. Leave Chrome security and download protections in place.
3. Start a local terminal session with your native ChatGPT sign-in.

   ```powershell
   & .\target\debug\jarvis.exe assistant --private --chrome-session
   ```

4. Enter the console's private pairing code only in the extension popup and choose **Pair**. Check for the **ON** badge. Never paste the code into a chat or website. Ask for the whole objective in one message. Compare the tab, window, title and origin with the intended page before approving any read.

The first listing can disclose titles, origins and focus state of **all eligible tabs** in that profile to ChatGPT. Keep sensitive pages out of the profile. Page reads and switching or scrolling have separate session grants scoped to a tab, window and origin. Navigation, clicks, edits, downloads and closing a tab each require exact confirmation. After verification, the task result records the exact approval and operation independently of the model's summary. Page scripts can react to an edit before form submission. Avoid sensitive forms. A supported download opens Chrome's **Save As** dialog. You choose the destination and the resulting path and size may go to ChatGPT.

Use `/cancel` to stop the task and `/revoke-all` to withdraw grants and end the pairing. Already dispatched actions or downloads can still have effects. Check Chrome before trying again. Relaunch for a new pairing code. Disconnecting leaves the extension installed. To stop using it, remove the extension in Chrome. See the [owner walkthrough and known limits](docs/verification.md#phase-12-paired-chrome).

### File management and Windows notifications

Start an interactive Windows console with `assistant --experimental-file-changes`. File plans preview up to 48 selected operations and show their effects before applying. Ordinary deletion sends files or selected directories to the Recycle Bin. Add `--allow-permanent-deletion` and use `/permanent-task <exact targets>` for irreversible deletion. The broker always requires exact confirmation for that batch.

- **Ask.** Use task-scoped access or `/access session confirm …`. Approve each immutable batch once.
- **Session.** Use `/access session routine metadata,create,mkdir,move,recycle ABSOLUTE_FOLDER`. Approve the scope once for eligible operations. Closing the console or revoking the grant ends access.
- **Trusted folder.** Use `/access trusted routine metadata,move,recycle ABSOLUTE_FOLDER` for a narrow persistent directory. Use `/permissions` to review it and revoke and reissue the operation categories to edit it. `/revoke-all` withdraws the saved policy too. The `permanent` category authorizes the directory only. Separate task opt-in and exact batch confirmation still apply.

Moves validate both ends. Copies and appends still need separate content permission, and copying needs a creation grant at the destination. Parent directories must exist when the batch is previewed. Use `/cancel` to stop further operations. Review an incomplete result before proposing another plan.

Windows attention notices use the notification area with no shortcut or administrator setup. Enter `/notifications test` in a standard or private console to check delivery. Use `/notifications off` for the current console or the `[notifications]` TOML table for saved preferences. Windows can suppress delivery. Use `/automation-inbox` for the separate persistent scheduler inbox. For read-only Recycle Bin totals and inventory, ask the assistant and approve the separate metadata request. [Disposable owner retest](docs/verification.md#phase-11f1-owner-acceptance)

### Storage, hardware and application inventory

Run `& $jarvis assistant --allow-system-details` in an interactive console. Ask “How much space is available on C:? Analyze the drive and rank folders, files and possible cleanup candidates. Report gaps and leave all files alone.” Review the exact root before approving. A drive scan can reveal private names, relative paths, dates, sizes and aggregate statistics to authenticated ChatGPT. Use a narrower directory when possible. Use `/cancel` to stop the task or `/revoke-all` to withdraw runtime grants.

The scanner reads metadata only. It reports sampled duplicates and review candidates without confirming redundancy, usage or safe deletion. Protected paths and time limits can leave significant gaps. For system questions try “Which GPUs are available and which processes are using memory now?” or “Look for UniLauncher in registered apps and possible taskbar shortcuts.” Shortcut names alone cannot be launched.

**Optional Everything search.** J.A.R.V.I.S. uses the installed `es.exe` on `PATH` to query the running Everything instance. If ES lives outside `PATH`, set `$env:JARVIS_EVERYTHING_ES` to its absolute executable path in the PowerShell session that launches J.A.R.V.I.S. Ask for the largest PDFs under a specific folder or a known-folder alias such as Downloads. The storage search approval identifies the resolved root and discloses the local ES query and native fallback. An existing exact metadata grant can be reused for native enumeration. Results identify the actual backend and why it fell back, when applicable. Indexed sizes are checked against live filesystem metadata. [ES documentation](https://www.voidtools.com/support/everything/command_line_interface/) · [Verification and limits](docs/verification.md#phase-122-consolidated-reliability)

The ES adapter requests UTF-8 output for Unicode filenames. Recycle Bin inventory reports unknown volumes and withheld names separately. To try scoped file plans, launch `& $jarvis assistant --private --allow-system-details --experimental-file-changes`. “Task queued” confirms acceptance. Wait for the operation result before requesting another change. [Measurements and disposable walkthrough](docs/verification.md#engineering-refinement)

## Configuration

Settings are optional. The default preferences file is `%APPDATA%\Jarvis\config.toml`. Make a private copy of the [full example](config.example.toml), or use the [minimal Workspace example](examples/workspace.example.toml) to see how to specify a time zone.

Native ChatGPT defaults to **GPT-6.2 Sol with Medium reasoning** for text, screenshots and delegated native requests. J.A.R.V.I.S. creates a missing preferences file and updates older native model and reasoning settings once while preserving Codex preferences. The assistant prints its model, effort and source at startup. Account availability is checked on the first request.

Use `assistant --native-model MODEL --native-reasoning-effort EFFORT` for a session override. Either flag can be supplied separately. Use `chatgpt model MODEL EFFORT` to save a deliberate change or `chatgpt model default` to restore Sol Medium. If the selected model is unavailable or the account rejects image input, choose any alternative explicitly.

```powershell
& $jarvis --config '.\examples\workspace.example.toml' assistant --allow-google
```

Keep credentials out of TOML. The [examples](config.example.toml) show model, timeout, search provider and memory settings with no account information.

## Permissions and privacy

- Workspace starts in ask-every-time mode. Use `/workspace-access` to inspect policies. For example, `/workspace-access gmail session` covers eligible Gmail reads until the console closes. `/workspace-access calendar today` covers eligible Calendar reads until local midnight and can survive a restart. The optional draft and local productivity categories are separate. Policies are installed through the local console and bound to the connection. Use `/revoke-all` to withdraw active and saved access.
- Sending mail, deleting drafts and changing events require exact confirmation. Saving or editing an ordinary draft can use its own policy if the owner enables it. OAuth scopes, command-line opt-ins and current resource checks remain required. Tools cannot grant access and Workspace does not run unattended.
- Authorized excerpts of messages, events and local files may go to native ChatGPT for reasoning. Workspace evidence stays out of ordinary chat history. Some follow-ups use short-lived references to retrieve a selected item again. `assistant --private` skips persistent memory. The active provider still receives the current request and any evidence approved for it.
- Credentials and daily grants are kept in Windows-user-protected local records. Optional memory and automation have their own local stores. Review the destination and full preview before approving a read or write.

## Known limitations

- Native Windows support is the current focus. Voice, isolated Chrome and desktop actions depend on installed software, device access and session conditions.
- Draft and event references expire. When a reference is stale or ambiguous the assistant may need to retrieve it again or ask.
- Search, documents and mail extraction are bounded. Some attachments, document formats and message bodies yield partial content. Shared-calendar mutation, attendee invitations and unattended Workspace access are outside the supported scope.
- Provider limits, model availability and account settings vary. See [verified workflows and pending acceptance](docs/verification.md).

## Development roadmap

The current build supports bounded local and browser workflows. Broader application and provider-account acceptance remain open. See the [development roadmap](docs/roadmap.md) and [verification record](docs/verification.md).

## Testing and contributing

Run `cargo test --locked -- --test-threads=1` for routine tests and `node --test tests/chrome-session.cjs` for simulated extension tests. These commands use fixtures and require no provider credentials. See the [contribution guide](CONTRIBUTING.md) and [private security reporting policy](SECURITY.md).

## License

J.A.R.V.I.S. source is licensed under [Apache License 2.0](LICENSE). See the [third-party licensing and provider notes](docs/distribution.md#source-license).

## Desktop continuity, skills and recovery

In the desktop build, open **Tools → Capability readiness** to see which launch options, account connections or approvals a feature needs. The optional `gui --allow-web` adds a public web switch for separately approved requests. Search needs the configured provider key described above. The optional `gui --allow-google --allow-productivity` makes approved goal reads and disabled reminder drafts available. Launch options grant no blanket access.

- **Tasks** searches the last 16 tasks in this session. A step can be verified, historical, pending, blocked, partial or uncertain. Quick Ask can display its previous checklist locally.
- **Tools → Personal notebook** saves only entries you choose. A fully verified worker card offers **Save summary** for a dated checklist without readings or file names. **Enable recall** allows matching notes to reach ChatGPT in ordinary text chat and Quick Ask for this session. Close the notebook to stop recall.
- **Tasks → Save as skill** creates an editable procedure from supported, verified checks. Review the sample request and steps. Save it, then separately enable it in **Skills**. Editing or restoring the previous version requires fresh review and leaves it disabled.
- **Tasks → Checkpoint off** offers **Save progress** and **Pause after step one** for the next typed request. Try “Read physical memory, check mounted drive capacity and summarize both.” A supported read-only plan uses the single protected slot. Resume explicitly in **Tools**, supplying the original path for folder checks. Completed evidence stays historical.
- In a control guide, **Review next action** appears when a verified action has a proposed follow-up. Each continuation requires fresh inspection and review. There is no automatic retry.

While Chrome stays connected, ask “What did I save in my notebook about Atlas?” after enabling recall, or “Review my active goals and upcoming reminders” for a separate local read. Saving a reminder draft leaves it disabled until you enable it. The checkpoint controls above also work while paired. None of these operations inherits tab access.

**Public web** closes the notebook and pauses desktop guides and control while on. Switch it off in Tools to use those features again. Chrome stays paired. Enabling web access, connecting Chrome and authorizing individual requests are separate decisions. See [verification and acceptance](docs/verification.md#phases-15a15c).

## Desktop context, window checks and schedules

**15D** · Open **Usage** under a reply or the Activity Console to see reported tokens and, for ordinary text turns, request bytes, model wait and requested tool calls. Before the first desktop task, controls that require an existing task are deferred. A long older reply may be represented by marked excerpts in the model context. The chat display keeps the full reply.

**15E** · From the desktop ink shortcut shown in Settings, choose **Guide this app** and approve the intended window. **Find a control** highlights one exact accessible label. **What changed?** compares the latest inspected labels and states with the last baseline. These two checks run locally. A circle, highlight or change report never approves interaction.

**15F** · Open **Tools → Automation → New schedule** with `gui --allow-google --allow-productivity`. Chrome can stay connected. Create a non-sensitive reminder or choose an existing fixed local workflow. Pick one time, a minute interval, or a daily or weekly Windows local time. **Save disabled** stores the draft locally. **Review schedule** previews the first occurrence and expiry. **Approve this schedule** authorizes only that revision. **Run approved schedules** starts the local scheduler for all approved entries. No Google account connection or Calendar write is needed for these local runs.

Leave the app open. Local schedules wait for pairing and active work to finish. Chrome tabs and Google accounts are outside the scheduler’s scope. Results appear in the local inbox. **Pause** withdraws that schedule's approval. **Stop desktop scheduler** ends this runner only. The separate **Stop automation** control sets the global stop latch. Re-enable the latch deliberately with `jarvis automation enable` only after reviewing stored approvals. See [checks and limits](docs/verification.md#phases-15d15f).
