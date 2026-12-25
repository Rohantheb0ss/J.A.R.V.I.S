# Security policy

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
