# Docker CLI type compatibility

The upstream pin advances from v0.92.0
(`38106be70f3ae96eb8632ef2f0568e927b454d19`) to
[`af189f023cac30437889432799eedf48e010c730`](https://github.com/devcontainers/cli/commit/af189f023cac30437889432799eedf48e010c730).
This is the single main-branch commit after v0.92.0, upstream PR #1366.
No newer release tag existed when checked on 2026-12-12.
The spec pin remains `c95ffeed1d059abfe9ffbe79762dc2fa4e7c2421`.

## Upstream diff assessment

- Docker invocation assembly uses typed, ordered option tuples, with user
  arguments between generated options and generated overrides. The refactor
  preserves argv, including joined `--sig-proxy=false` and `--userns=keep-id`.
- Compile-time environment evidence guards conditional commands, options and
  fixed values (Podman, WSL containers, Linux, SELinux, BuildKit and GPUs).
  These guards are internal TypeScript implementation details.
- Published declarations expose commands, option names and values, joined-option
  names, inherited environment conditions, and readonly inspect/event output
  shapes. Removed output fields were unused upstream, not removed from Docker.
- Upstream build and watch commands emit the declaration artifact. New tests
  snapshot representative Docker argv and check the types at compile time.
  Existing utility and metadata tests adapt to the typed invocation API.
- There are no new devcontainer flags, config properties or runtime features.
  Native Rust runtime behavior does not need a corresponding refactor.

## npm surface

The `devcontainer-rs` and `@devcontainer-rs/cli` npm packages expose
`dist/spec-shutdown/dockerCLITypes.d.ts` through type-only imports with a `.js`
suffix, matching the upstream package's deep-import layout. There is no runtime
JavaScript module at that path and no new runtime dependency.

The source contains only type declarations and can be staged directly as a
declaration file. Packaging reads it verbatim from the canonical `upstream/`
submodule and includes its license as `UPSTREAM-LICENSE.txt`. No upstream source
copy is maintained in the project-owned tree. Package preparation therefore
requires initialized submodules, including in the npm publication workflow.

These declarations describe the pinned upstream baseline. They are not an
exhaustive native engine protocol: native extensions, user-supplied arguments
and Docker Compose may require additional handling. Like upstream, this is a
version-specific type surface rather than a stable API.

`make npm-package-smoke` packs and installs both entry packages, compares the
installed declarations and license with the submodule, compiles consumers that
exercise the public type surface, and confirms unknown options and invalid fixed
values fail compilation. It uses TypeScript from `upstream/node_modules`; run
`npm install --prefix upstream --ignore-scripts --package-lock=false` first.
CI runs the same package check. Native argument forwarding, BuildKit, Features,
Podman and exec coverage remains mapped in `test-coverage-map.md`; the complete
upstream snapshot matrix is not claimed as native coverage.
