# Native distribution

## Release artifacts

- GitHub Releases is the active distribution channel.
- `dist-workspace.toml` is the release artifact baseline for cargo-dist.
- `.github/workflows/devcontainer-release.yml` builds release archives for Linux x64 (glibc), Linux x64 (musl), Linux arm64 (glibc), Linux arm64 (musl), macOS x64, and macOS arm64 with cargo-dist.
- Each release artifact currently includes a compressed archive and a SHA-256 checksum file.
- npm publishes two wrapper entrypoints:
  - `devcontainer-rs` for `npx devcontainer-rs`
  - `@devcontainer-rs/cli` for `npx @devcontainer-rs/cli`
- npm also publishes scoped native packages under `@devcontainer-rs/devcontainer-*` for the supported target matrix.
- npm publication uses npm Trusted Publishers from `.github/workflows/devcontainer-release.yml`; the workflow does not use a long-lived `NPM_TOKEN`.
- PyPI publishes the same native CLI as the `devcontainer-rs` package. Installing it exposes the `devcontainer` executable on `PATH`.
- Homebrew publishes the `devcontainer-rs` formula to the `jooh/tap` tap, backed by the `jooh/homebrew-tap` repository. The formula installs the same native `devcontainer` executable from GitHub Release archives.

## Artifact isolation contract

Package smoke tests run after the build job uploads its cargo-dist archive, wheel, and self-contained smoke harness. The smoke job starts on a fresh runner, does not check out the repository, downloads the bundle under the runner's temporary directory, and fails if repository source markers are present. This catches runtime dependencies on compile-time or checkout-relative paths that an in-repository smoke test can hide.

Pull requests exercise representative Linux x64 GNU and macOS arm64 packages through this boundary. The release workflow exercises every supported archive and wheel before publication; musl packages run inside Alpine with only the downloaded bundle mounted. GitHub Release, PyPI, and npm publication cannot start until those jobs pass.

## npm install flow

The npm wrappers ship JavaScript launchers plus the pinned upstream Docker CLI type declarations and their license. The declarations support type-only imports from `dist/spec-shutdown/dockerCLITypes.js`; they describe the upstream baseline rather than native extensions. The launchers resolve the correct prebuilt native package for the host OS, CPU, and Linux libc at install/run time without downloading binaries after installation.

```bash
npx devcontainer-rs --version
npx @devcontainer-rs/cli --version
npm install -g devcontainer-rs
```

Global installation exposes both `devcontainer-rs` and `devcontainer` on `PATH`. The scoped `@devcontainer-rs/cli` wrapper exposes `devcontainer`.

## PyPI install flow

PyPI is a convenience channel for enterprise environments that already approve Python package installation:

```bash
uv tool install devcontainer-rs
```

`pipx install devcontainer-rs` is also supported. The package ships platform-specific wheels with the Rust binary embedded; it does not provide a Python API and does not download a binary during installation or first run.

The initial PyPI wheel set matches the standalone release targets:

- Linux x64 glibc (`manylinux2014_x86_64`)
- Linux x64 musl (`musllinux_1_2_x86_64`)
- Linux arm64 glibc (`manylinux2014_aarch64`)
- Linux arm64 musl (`musllinux_1_2_aarch64`)
- macOS x64
- macOS arm64

## Homebrew install flow

Homebrew is distributed through a tap because the Homebrew core formula named `devcontainer` already tracks the upstream Node.js implementation:

```bash
brew install jooh/tap/devcontainer-rs
devcontainer --version
```

The tap repository owns formula publishing. Its scheduled/manual workflow reads the latest public `jooh/devcontainer-rs` release, renders `Formula/devcontainer-rs.rb`, and commits the change back to `jooh/homebrew-tap` with that repository's short-lived `GITHUB_TOKEN`.

Homebrew maps the backing repository `jooh/homebrew-tap` to the tap shorthand `jooh/tap`. The source release workflow only publishes release assets; it does not need write access to the tap.

## Local build flow

- `scripts/standalone/build.sh <target>` builds the Rust release binary and places it under `dist/standalone/`. Supported Linux targets are `linux-x64`, `linux-x64-musl`, `linux-arm64`, and `linux-arm64-musl`.
- `scripts/standalone/build-linux-x64-musl.sh` and `scripts/standalone/build-linux-arm64-musl.sh` build musl artifacts for older-glibc distro compatibility.
- `scripts/standalone/smoke.sh <binary>` runs the repo-owned smoke commands from temporary working, home, and temp directories rather than the checkout.
- `scripts/standalone/archive-smoke.sh <archive>` extracts a cargo-dist archive, requires exactly one packaged `devcontainer` executable, and runs the standalone smoke against it.
- `~/.cargo/bin/dist build --artifacts=local --target <triple> --allow-dirty` builds the cargo-dist archive into `target/distrib/`.
- `git submodule update --init --recursive` initializes the canonical upstream sources needed by npm package preparation.
- `node build/prepare-npm-packages.js --artifacts-dir target/distrib --output-dir dist/npm` stages the publishable npm wrapper/native packages from dist outputs and the upstream declarations/license from the submodule.
- `npm install --prefix upstream --ignore-scripts --package-lock=false` installs upstream TypeScript tooling for the package checks.
- `make npm-package-smoke` verifies the wrapper/native tarballs with local `npm pack` installs, command execution and positive/negative type-only consumers of both entry packages.
- `make pypi-wheel-smoke` builds a local wheel with `uv`, installs it into an isolated environment, verifies its package-metadata version, and runs the standalone smoke against the installed `devcontainer` executable. `scripts/standalone/pypi-wheel-smoke.sh <wheel>` performs the install-and-smoke phase for an existing wheel without reading repository metadata.
- `make homebrew-distribution-check` verifies that this repository delegates formula publishing to the tap. The tap-owned formula renderer and workflow checks live under `tap/`.

Local smoke targets keep the feedback loop fast and isolate process state, but the source checkout still exists elsewhere on the machine. The fresh CI job is the authoritative guard against absolute paths embedded at compile time.

## Current limitations

- The repository no longer ships or maintains the old bundled-Node installer path.
- Release automation does not currently sign artifacts or notarize macOS builds.
- PyPI publication requires a PyPI Trusted Publisher configured for `.github/workflows/devcontainer-release.yml` and the `pypi` GitHub environment.
- PyPI publication uses PyPA's trusted publishing action with duplicate-file skipping so reruns can recover from partial releases.
- npm publication requires npm Trusted Publisher entries for each npm package, pointing at the same `.github/workflows/devcontainer-release.yml` workflow and the `npm` GitHub environment. The release job skips native npm package names that have not been registered yet and prunes them from wrapper optional dependencies for that publish.
- Homebrew formula publication is tap-owned and scheduled, so a source release can be available on GitHub/PyPI/npm before the tap cron commits the formula update.
- Compatibility tooling in `package.json` is not part of the runtime distribution path.
