# Security policy

## Pilot experiment

Opening the panel pins at most a local window identity. It does not inspect the control tree or start audio. UI Automation inspection needs local approval and may share visible control labels and states with the selected native model. Sending a Pilot prompt first shares the submitted text and at most one previously admitted same-window request with native ChatGPT to choose a route. This step includes no window contents, title, image, grants or action tools. Denial stops inspection and keeps the declined request out of follow-up history. It cannot recall the initial prompt. Do not use Pilot over sensitive surfaces. Pilot has no video, file or general tool route. A Chrome action requires an explicitly selected Chrome process, the existing paired session and the browser worker's normal scope checks and confirmations. Chrome receives no Windows grant. Ordinary Chrome actions use the extension and main window approvals. In Pilot, an explicitly requested physical click requires its own local review of the cursor move and click in addition to any Chrome session grants. Only the pinned Pilot task may use Windows input, once. Extension probes cannot arm the mouse. A model routing error can propose the wrong mode. Check the approval text and decline if it does not match your intent. A hover may change the page even if the subsequent click is blocked. Dynamic pages can still change between the last check and dispatch. Never approve a sensitive target. A default new tab opens in the last focused normal window, with no Incognito access. The request and result follow the ordinary Tasks lifecycle. Intentional dictation sends audio to Gemini Live and returns an editable draft. The model can suggest a route. Speech and model output cannot grant access or confirm a proposal.

A deliberate correction stops dispatch before dictation begins. Speech stays provisional until submitted locally. Partial text goes to the current Pilot surface only. Changing window retires the old run and clears its tickets and control references. Recheck the executable, PID and position before accepting the new window. A submitted objective and compact receipts, including any verified Calculator result, may inform requests on the next target. Close Pilot to drop this context. Select only nonsensitive windows.

Visual guide requires inspection, local capture and a separate single-use sharing decision. The image is the selected window's client area. It can include private information that accessibility and credential filters miss. Inspect the preview or discard it. A transmission decision expires with the preview after 90 seconds. No pixels or image questions enter Pilot history. Revocation cannot recall data already sent. A visually estimated location can never authorize input.

For Windows controls, physical input requires an explicit local mouse confirmation. One exact review covers a real cursor move followed by one left click. The center is derived from verified UI Automation bounds. No raw coordinate tool, keys, drag, multi-click or image-driven dispatch. The active window, obstruction, capture, cursor and UIA hit checks reduce risk but Windows cannot make hit testing and input atomic. A cursor move can produce hover effects even when a click is subsequently blocked. A partially accepted button pair can only request release. Treat any unverified effect as uncertain.

Native Act binds one local decision to the inspection lease, process, window, observed control identities, geometry and effect. It revalidates before calling native patterns. Input detection compares the Windows last-input time from the native review handler through arming and monitors raw-input **notifications** during dispatch. It does not decode or log keyboard or mouse payloads. Timing before the native decision handler, same-tick input and an already entered UI Automation call cannot be guaranteed interruptible. An interruption can leave a real partial effect. Review it locally. No unattended resume, retry or rollback. See [Pilot](docs/guidance.md#pilot-on-windows).

The [combined desktop](docs/combined-desktop.md) keeps separate decisions for inspection, local capture, sharing and exact actions. Guide observations and circled pixels cannot authorize clicks. Its separate Review action requires a fresh local decision. Paired searches require a normal Chrome window and approved search terms. A withdrawn evidence grant stops the next tool batch or answer. Cancelling a transfer cannot recall bytes already sent.

## Video review in the experimental GUI

Dropping a recording previews it locally. The explicit Gemini action shares the whole original file, including audio and embedded metadata, with Google. Avoid private material. The API key stays in Rust and follows the existing Gemini settings. This uses a single inline interaction with store disabled. That setting controls interaction history and does not guarantee zero provider retention. The separate ChatGPT path shares only reviewed stills. Cancelling or revoking access cannot retrieve data already transmitted. Neither review provides tool authority. No recording is written to assistant history.

### Interactive desktop actions

Main-window typed requests can use native UI Automation with the three explicit launch gates and independent inspection and exact-action approvals. Review the target process, controls, text, sequence and expected effect locally. Labels and images are untrusted. A launch gate, a guide or a provider cannot authorize a change. Do not use this mode for credentials, payment data or security prompts. Password and sensitive-screen detection depends on application accessibility metadata and cannot identify every secret.

During approved execution J.A.R.V.I.S. observes Windows mouse and keyboard activity for cancellation, without reading typed text, button payloads or coordinates. Held-input checks retain no key history. No input is injected or swallowed. A stop prevents later dispatches but cannot undo a command already in flight. Check the application before issuing a fresh request. See [the walkthrough](docs/guidance.md#desktop-control-and-takeover).

## Experimental Windows control and voice

Desktop control defaults off. `gui --allow-ui-control` requires `--allow-ui-inspection` and `--allow-system-details`. Window discovery uses process identity locally. Only a local inspection decision can disclose the selected window's bounded control metadata to native ChatGPT. A standalone conversation proposal can open review, never act. The ordinary guide has no interaction tool. Only the separate **Review action** handoff can present a native mutation, and every dispatch needs an exact, single-use decision in that same overlay. Review the process, window, ordered operations, text and expected result carefully. Focus can switch applications and some native providers may activate their window.

The capture lane cannot use control. Visual suggestions, UI text, speech and model output never authorize actions. Password and suspected credential surfaces are blocked, including checks after each batch transition. GUI text entry is limited to empty nonsensitive controls. These filters cannot identify all private data. Use only non-sensitive apps. Never dictate secrets. No physical input, clipboard editing, desktop recording, keyboard hooks, blanket approvals or automatic replay. Stop or revoke if the target changes. An interrupted call may already have taken effect. Inspect locally before trying again.

The mic button sends audio to the configured Gemini Live service while recording. The local window must acknowledge the same recording session. Dismissal discards the draft and closes the stream. Audio already sent cannot be recalled. The dictation session has no action tools. Review its editable text before sending to ChatGPT. Separate local speech playback pauses during dictation.

## Experimental read-only guidance

Only the dedicated ink window can start a guide or answer its expiring approval challenge. The normal message dispatcher cannot deserialize either internal request. A hotkey pins the foreground identity. It grants no access. UIA inspection requires both launch switches, the existing broker and local confirmation. Named controls and IDs from the approved window may be sent to native ChatGPT with the question. Avoid sensitive applications. Password fields, sensitive labels and unsupported targets restrict access. Detection cannot identify every secret.

A crop needs the additional vision launch switch, approval for local capture, a visible local preview and a separate one-use transmission decision. Only the cropped rectangle may leave the app. The source window frame is processed in memory. A circle selects its enclosing rectangle. Check it for private information. Occlusion checks sample nine points and cannot detect every covering surface. No screen history, logs of pixels, raw input monitoring or implicit control grant. Close the guide or revoke to stop. A completed transmission cannot be retracted.

Chrome can stay connected during separately authorized Windows requests and folder reviews. Each folder inventory needs its own directory metadata approval. The worker cannot use tab grants, read contents or change files. Paired chat reports local worker status without returning the plan, folder path, grant labels or results. Detailed results stay in Tasks. Main chat routes desktop control to a separate Windows-only turn. Paired Gemini 4 Live has a private task scope. Local approval of the exact instruction permits one read-only ChatGPT task, including return of the result to Gemini. A revision requires new approval. The worker receives no runtime grants, Chrome data, files, action capabilities, skills or persistent memory. A spoken confirmation cannot release the approval gate. Results and task references are scoped to the submitting voice session. Task records remain available locally in Tasks. Pairing by itself never activates the microphone.

Chrome can remain paired and idle during desktop guidance. Guide this app and Ask about control require read-only approval for the selected window. Asking a question shares bounded control metadata with ChatGPT. These guides cannot capture images. Circle & explain keeps control labels local and requires separate approvals for image capture and sending the reviewed crop. Changing modes requires a new guide. Neither read-only mode can call Chrome tools or perform desktop actions. Leaving guidance for action review requires the dedicated local control described above. Tab grants never authorize inspection, capture or transmission. Active tasks and incomplete pairing block startup.

Guidance output is untrusted. A control guide can point only at checked UIA IDs. A separate image request can return text or up to five illustrated captions. Rust validates each stroke and the click-through view clips it to the approved crop. Visual coordinates are estimates and cannot verify a control, interact with it or authorize access. No interaction tool is registered in the guide. A lesson follow-up can create a bounded editable draft, never submit it. Review any generated draft before sending.

## Gmail and Calendar with Chrome connected

Use a separate typed request for each service in chat or Quick Ask. Never paste private tab data you do not want sent to the reasoning provider. Neither handoff accepts arguments. Rust supplies your original message and keeps browser context out of account requests. Only approved reads may return private data to ChatGPT. Mail and Calendar use separate references. Disconnecting or replacing Chrome invalidates the paired context.

Gmail compose consent is optional and requires the same connected Google account. It preserves existing Calendar consent. Chrome permissions cannot grant mailbox access. While paired, draft changes, delivery and event changes require exact approval in the main window. Quick Ask cannot grant permission or start consent.

## Timetable imports

Use the dedicated drop target only for images you intend to send to native ChatGPT. Choosing an image there is consent for that analysis. It does not grant Calendar access. Screenshot bytes and extracted rows stay out of conversation history, logs, skill files and saved preferences. Discarding the review or finishing an import releases the local screenshot. Cancellation cannot recall data already transmitted.

Class text is untrusted. The skill has no tools and cannot select a calendar, approve a write or change permissions. Rust checks the sheet and uses an independent Google read grant plus existing OAuth consent and an exact one-use batch decision. Edits invalidate the local preview. The editor is locked while an approval is pending. The optional Calendar session read policy covers foreground chat too. Only explicit local actions can enable it. The timetable workflow processes Calendar responses locally.

Only scheduling defaults and the selected calendar ID are stored in local WebView preferences. Existing protected Google receipts retain operation IDs, outcomes and earlier verified event IDs. They contain no image or timetable text. Unresolved receipts block new writes. A partial batch may leave verified events in Calendar. Reconcile uncertain outcomes manually before clearing the existing receipt.

## Desktop preview

Build only trusted frontend assets. The bundled local WebView is part of the trusted approval surface. It has event subscription and narrow application commands. There is no generic filesystem, shell or remote navigation interface. Treat any displayed response as untrusted text. Never enter credentials in the command box.

The GUI accepts task-directory metadata notices with the folder launch gates and pending Google Workspace notices with the Google launch gates. Google writes also require saved OAuth consent and an exact preview. Rust maps a random single-use dialog identifier to the broker decision and rejects unsupported prompts. Preview text is displayed literally. The decision cannot supply a replacement scope. Settings can revoke runtime access and cancel work. Changing layouts leaves tasks active. Quit ends the session. Keep sensitive results out of screenshots and the clipboard. Display preferences persist locally. Approval codes, task text and transcripts are excluded from those preferences.

Image attachments stay in memory. Sending an attachment explicitly shares the original image bytes and any embedded metadata with the configured native ChatGPT model. Rust checks the actual format, decoded dimensions and upload budgets before dispatch. The image round has no tool authority. Later turns may receive a bounded text interpretation from the current conversation. Raw images are sent again only if the user attaches them again. Cancellation cannot recall bytes already sent to a provider.

## Reporting a vulnerability

Use **Security → Advisories → Report a vulnerability** in the project's GitHub repository once private reporting is enabled. If the feature is unavailable, ask the maintainer for a private channel without sharing vulnerability details or sensitive material publicly.

Include the affected version or commit, Windows version, feature flags, expected behavior, observed impact and steps using synthetic data. Redact account identifiers, paths, OAuth material, approval codes and private content. If a real credential was exposed, revoke or rotate it through its provider.

## Scope

The initial release will receive security fixes on the default branch. The project currently has no supported release series or response-time commitment. Relevant reports include permission bypass, credential exposure, cross-account access, unauthorized mutation and unintended disclosure of local or Workspace data.

Local Windows permissions and the assistant permission broker govern access on the device. Enabled workflows can send information to authenticated providers. See the [privacy model](README.md#permissions-and-privacy) and [provider distribution notes](docs/distribution.md).

Typed workflow proposals are limited to the read-only operations described in the [architecture](docs/architecture.md). A proposal grants no access. Folder execution and resume require current authorization for the exact scope. Checkpoints exclude reusable grants, raw prompts and folder listings.

Local checkpoint errors do not authorize retries or replacement of an existing record. Browser reply polling never resends the operation. The desktop bridge keeps broker decisions separate from model-visible progress and rejects stale or mismatched decisions. Console-only controls remain restricted to the console.

## Desktop notes, procedures and continuity

The local notebook uses the existing SQLite memory store in a separate directory for each ChatGPT profile. Its directory name is a digest of profile and identity fields. This separates profiles within the app and does not encrypt notebook contents. Keep secrets and sensitive records out of notes. The desktop never imports CLI memories into recall implicitly. Only the main window can save or forget entries and opt into recall. Matching historical notes may then be included in supported native ChatGPT requests. Closing the notebook, changing profiles, reloading the window, starting Chrome pairing, enabling public web or revoking access ends recall. Removing a note cannot recall data already disclosed to a provider.

Saved task summaries come from completed, fully verified worker records. Procedures are local, data-only skill packages shared through the existing skills directory. Review their contents before enabling. The previous version is kept outside the model-visible manifest. No note, procedure, guide receipt or checkpoint confers authority. Resuming a folder plan requires the original scope and current permission. A guide can retain action names for review during the session. Fresh targets and exact approvals are mandatory. Uncertain actions are never replayed.

## Desktop schedules and guidance

The local automation store can contain reminder text. Avoid secrets. Chrome pairing invalidates an unfinished schedule review. Approved local schedules can run when the app is idle while Chrome stays connected. The browser and Quick Ask cannot issue schedule commands. The scheduler has no access to browser grants, page data or Google accounts. The scheduler runs only after a trusted local start, with independent time-limited authorization for each exact schedule. Model-created reminder drafts stay disabled. Editing an entry removes its approval. Quitting the app ends its runner. Pause individual schedules to prevent another scheduler from running them. Use **Stop automation** for the durable stop across processes.

The controls guide compares accessible labels and states for one approved window in memory. Local lookup and comparison do not capture or transmit an image. Asking a model about the window can transmit control metadata as disclosed in the inspection prompt. Treat app labels, marked chat excerpts and suggested steps as untrusted context. Only a new local decision can approve a native action.

## Desktop search credentials

Enter an Exa key only in the masked main-window Settings field. Keep it out of chat, configuration and approval text. The Windows user’s protected record is separate from Gemini, Google and ChatGPT. Windows DPAPI protects it at rest. Software running under the same Windows identity may still access it. A session override ends with the app. Forgetting clears both the saved and session keys but cannot remove an inherited environment variable or revoke a key at Exa.

Saving a key does not contact Exa. Approved queries go to the configured provider and results may go to the reasoning provider. Review each query and URL. Matching known credentials are filtered, but arbitrary private text or encoded secrets cannot be reliably detected. Use the provider dashboard to revoke any exposed key.
