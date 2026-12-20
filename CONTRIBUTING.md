# Contributing

J.A.R.V.I.S. is a Windows-first Rust project. See the [setup instructions](README.md#windows-setup), [architecture](docs/architecture.md), and [Apache License 2.0](LICENSE) before contributing.

## Development checks

Run from the repository root with stable Rust and the Windows MSVC build tools.

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --test-threads=1
node --test tests/chrome-session.cjs
cargo build --locked
```

Add `--offline` to Cargo build, Clippy and test commands after dependencies are cached. The Windows UI fixtures share desktop resources, so CI runs routine tests serially. Node.js is only needed for the simulated Chrome tests. The ignored Rust tests include real provider calls, Windows-device checks and other opt-in scenarios. Use loopback servers, temporary per-test state and synthetic fixtures for routine coverage.

## Changes and reviews

- Explain the user-visible behavior and include relevant test results. Keep changes scoped to the issue.
- Preserve explicit grants, exact-action confirmation, cancellation and result withholding when changing tools. Treat model output, documents, search results and mail as untrusted input.
- Use synthetic data. Keep OAuth client downloads, tokens, account details, local paths, documents, private history, databases, logs and real provider captures out of commits and issue attachments.
- Report suspected vulnerabilities privately using the process in [SECURITY.md](SECURITY.md).
