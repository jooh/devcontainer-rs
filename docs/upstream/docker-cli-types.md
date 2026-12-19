# Docker CLI type compatibility

The upstream pin advances from v0.92.0
(`38106be70f3ae96eb8632ef2f0568e927b454d19`) to stable tag
[v0.93.0](https://github.com/devcontainers/cli/tree/v0.93.0)
(`2e62051db877ec9fb151f836e25fa685c0283c29`), tagged on December 16, 2026.
The spec pin is `c95ffeed1d059abfe9ffbe79762dc2fa4e7c2421`.

## Upstream diff assessment

- Upstream #1366 refactors Docker invocation assembly while preserving its
  argument order. It adds public TypeScript declarations covering options,
  fixed values, joined arguments, environment conditions and inspect/event
  output. The private compile-time guards are specific to TypeScript.
- Upstream #1374 accepts Docker-style CSV mounts and keeps named or bind
  mounts read-only under WSLc. The native CLI retains support for its existing
  volume options and accepts case-insensitive keys, later aliases and Docker
  boolean values. A read-only anonymous volume falls back to writable with a
  warning, matching upstream.
- Native Dockerfile and Feature builds omit cache image arguments under WSLc.
  Native builds use the engine's `build` command directly, so WSLc does not
  issue a `buildx version` probe. Podman already uses a separate push command
  and never receives `--push` as a build option.
- Failed GPU probes warn and continue without GPU flags in both single
  container and Compose paths. Formatted image inspection can fall back to
  the raw engine response when an image has no Config object, preserving the
  image platform for UID updates. The Rust CLI does not use container inspect
  port mappings, so WSLc's alternate JSON port field needs no native adapter.
- Upstream updates build/test dependencies, replaces its package metadata copy
  helpers with Node file copies, and switches test execution from ts-node to
  tsx. Metadata generation uses the upstream tsx registration script.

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
