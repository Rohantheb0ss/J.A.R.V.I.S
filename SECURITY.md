# Security policy

## Experimental read-only guidance

Only the dedicated ink window can start a guide or answer its expiring approval challenge. The normal message dispatcher cannot deserialize either internal request. A hotkey pins the foreground identity. It grants no access. UIA inspection requires both launch switches, the existing broker and local confirmation. Named controls and IDs from the approved window may be sent to native ChatGPT with the question. Avoid sensitive applications. Password fields, sensitive labels and unsupported targets restrict access. Detection cannot identify every secret.

A crop needs the additional vision launch switch, approval for local capture, a visible local preview and a separate one-use transmission decision. Only the cropped rectangle may leave the app. The source window frame is processed in memory. A circle selects its enclosing rectangle. Check it for private information. Occlusion checks sample nine points and cannot detect every covering surface. No screen history, logs of pixels, raw input monitoring or implicit control grant. Close the guide or revoke to stop. A completed transmission cannot be retracted.

Chrome can remain paired and idle during desktop guidance. Guide this app and Ask about control require read-only approval for the selected window. Asking a question shares bounded control metadata with ChatGPT. These guides cannot capture images. Circle & explain keeps control labels local and requires separate approvals for image capture and sending the reviewed crop. Changing modes requires a new guide. Neither mode can call Chrome tools or perform desktop actions. Tab grants never authorize inspection, capture or transmission. Active tasks and incomplete pairing block startup.

Guidance output is untrusted. A control guide can point only at checked UIA IDs. A separate image request can return text or up to five illustrated captions. Rust validates each stroke and the click-through view clips it to the approved crop. Visual coordinates are estimates and cannot verify a control, interact with it or authorize access. No interaction tool is registered in the guide. A lesson follow-up can create a bounded editable draft, never submit it. Review any generated draft before sending.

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
