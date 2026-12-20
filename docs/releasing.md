# Preparing the first public release

The source candidate consists of the Rust package and lockfile, Rust toolchain configuration, application and extension source, routine tests, synthetic fixtures, example configuration, sample skills, public documentation and Windows CI. Build artifacts, owner acceptance folders, local development notes, credentials, native host manifests, protected runtime state and diagnostic captures belong outside the candidate.

## Owner checklist

1. Confirm the right to publish the project name and all source and examples. Confirm Apache-2.0 or another license, add the license text and set the Cargo license field. Review dependency notices before distributing binaries. Confirm the provider requirements for any integrations you intend to offer publicly. [Distribution and licensing](distribution.md)
2. Review the working tree and the exact proposed first-commit paths. Keep owner fixtures and local records private. Rotate any provider credential you independently find exposed and check its access history.
3. Run the [development checks](../CONTRIBUTING.md#development-checks). Run a current RustSec advisory check with `cargo audit` when the tool and database are available. Enable private vulnerability reporting when you create the repository. [Security policy](../SECURITY.md)
4. Stage the reviewed paths explicitly. Review `git diff --cached --name-status` and the full staged diff locally before committing. Check again after adding the license. Use the commit message `Prepare J.A.R.V.I.S. for initial public source release`.
5. Create an empty public GitHub repository after the local review. Add that repository as the remote and push only `main`. Check the published file tree, rendered README, license, and Windows CI result. Keep local tooling refs out of the push.

The intended staging command, once an owner-approved `LICENSE` exists, is below. Run it only after checking today's candidate paths.

```powershell
git status --short --ignored
git ls-files --cached --others --exclude-standard
git add -- .gitignore .github/workflows/ci.yml Cargo.toml Cargo.lock rust-toolchain.toml README.md CONTRIBUTING.md SECURITY.md LICENSE config.example.toml examples/workspace.example.toml docs/architecture.md docs/distribution.md docs/releasing.md docs/roadmap.md docs/verification.md src tests skills chrome-extension
git diff --cached --name-status
git diff --cached --check
```

Use the repository URL from your GitHub project after the staged review.

```powershell
git commit -m "Prepare J.A.R.V.I.S. for initial public source release"
git remote add origin https://github.com/YOUR-ACCOUNT/YOUR-REPOSITORY.git
git push -u origin main
```
