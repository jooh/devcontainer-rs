# devcontainer-rs

[![PyPI](https://img.shields.io/pypi/v/devcontainer-rs.svg)](https://pypi.org/project/devcontainer-rs/)
[![npm](https://img.shields.io/npm/v/devcontainer-rs.svg)](https://www.npmjs.com/package/devcontainer-rs)
[![Homebrew](https://img.shields.io/badge/Homebrew-tap-informational?logo=homebrew)](https://github.com/jooh/homebrew-tap)

This repository hosts a native Rust implementation of the Dev Containers CLI, with compatibility tracked against the pinned upstream TypeScript sources in `upstream/` and the pinned specification assets in `spec/`.

The shipped runtime is the Rust binary in `cmd/devcontainer`. Node is kept only for lightweight compatibility tooling such as upstream/spec drift checks, generated compatibility inventories, and the parity smoke harness.

The [user guide](https://www.johancarlin.com/devcontainer-rs/) covers installation,
usage, enhancements over upstream, and the generated native CLI reference.

## Install

Run the CLI without adding it permanently to your environment:

```bash
uvx --from devcontainer-rs devcontainer --version
npx @devcontainer-rs/cli --version
```

Install it with Homebrew:

```bash
brew install jooh/tap/devcontainer-rs
devcontainer --version
```

Homebrew resolves `jooh/tap` from the tap repository
`jooh/homebrew-tap`.

## Docker CLI types

Both npm entry packages include the pinned upstream Docker invocation types for
tools that implement a Docker-compatible CLI:

```ts
import type { DockerOptionName } from '@devcontainer-rs/cli/dist/spec-shutdown/dockerCLITypes.js';

type Unhandled = Exclude<DockerOptionName<'run'>, '--init' | '--mount'>;
```

Use the same path under `devcontainer-rs` for the unscoped package. These are
type-only imports with no JavaScript module at that path. The declarations
describe the upstream compatibility baseline, including environment conditions
and joined options; native extensions and user-provided arguments may go beyond
it. Docker Compose is outside this type surface. See the
[compatibility notes](docs/upstream/docker-cli-types.md) for scope and provenance.

## Stable Runtime Environment Defaults

`devcontainer-rs` supports convenience environment variables for stable local
runtime defaults. These are repo-specific extensions: explicit CLI flags take
precedence, and unset or blank environment variables preserve the current
defaults.

For Podman-based local use:

```bash
export DEVCONTAINER_DOCKER_PATH=podman
export DEVCONTAINER_DOCKER_COMPOSE_PATH=podman-compose
devcontainer up --workspace-folder .
```

To always refresh a remote image when `up` creates or recreates the container,
use the native `--pull-always` extension:

```bash
devcontainer up --workspace-folder . --pull-always
```

For plain image configurations, the runtime explicitly pulls the source image.
For Compose configurations, it resolves, merges, and interpolates the effective
configuration, then determines the active `runServices` set and its dependency
closure. Build-backed services are excluded; for each unique remaining remote
image, it directly invokes the selected engine and checks the exit status of
each call (`pull IMAGE` or `pull --platform PLATFORM IMAGE`).
Dockerfile, Compose, and Feature builds use build-stage `--pull` where needed to
refresh remote bases, without force-pulling locally generated final tags such as
Feature or UID-update images. During `up`, this refresh happens before the final
existing-container lookup and reuse/start/create decision. An existing container
can therefore still be reused after its source is refreshed; combine the option
with `--remove-existing-container` when replacement is required.

To use the same non-standard config path across commands:

```bash
export DEVCONTAINER_CONFIG=.devcontainer/podman/devcontainer.json
devcontainer up --workspace-folder .
devcontainer exec uv sync
```

`DEVCONTAINER_CONFIG` accepts the same absolute or relative paths as `--config`.
Relative paths resolve against `--workspace-folder` when it is provided, or the
current directory otherwise. Container engine path values are executable paths,
not shell command strings with arguments. Use
`DEVCONTAINER_DOCKER_COMPOSE_PATH=podman-compose`, not
`DEVCONTAINER_DOCKER_COMPOSE_PATH="podman compose"`.

| CLI flag | Environment variable |
| --- | --- |
| `--config` | `DEVCONTAINER_CONFIG` |
| `--docker-path` | `DEVCONTAINER_DOCKER_PATH` |
| `--docker-compose-path` | `DEVCONTAINER_DOCKER_COMPOSE_PATH` |
| `--buildkit` | `DEVCONTAINER_BUILDKIT` |
| `--user-data-folder` | `DEVCONTAINER_USER_DATA_FOLDER` |
| `--container-data-folder` | `DEVCONTAINER_CONTAINER_DATA_FOLDER` |
| `--dotfiles-repository` | `DEVCONTAINER_DOTFILES_REPOSITORY` |
| `--dotfiles-install-command` | `DEVCONTAINER_DOTFILES_INSTALL_COMMAND` |
| `--dotfiles-target-path` | `DEVCONTAINER_DOTFILES_TARGET_PATH` |
| `--gpu-availability` | `DEVCONTAINER_GPU_AVAILABILITY` |
| `--update-remote-user-uid-default` | `DEVCONTAINER_UPDATE_REMOTE_USER_UID_DEFAULT` |
| `--mount-workspace-git-root` | `DEVCONTAINER_MOUNT_WORKSPACE_GIT_ROOT` |
| `--mount-git-worktree-common-dir` | `DEVCONTAINER_MOUNT_GIT_WORKTREE_COMMON_DIR` |
| `--workspace-mount-consistency` | `DEVCONTAINER_WORKSPACE_MOUNT_CONSISTENCY` |

## Why

The main point of all this is to distribute a fat binary that implements dev containers without bringing in the whole node stack. In enterprise contexts this can be helpful.

Eventually we may also *extend* the upstream devcontainers/cli with additional functionality.

## Repository layout

- `cmd/devcontainer/`: native Rust CLI crate.
- `cmd/devcontainer/src/runtime/`: native runtime subsystems for container-backed commands.
- `acceptance/`: repo-owned manual acceptance scenarios and suite manifest.
- `upstream/`: canonical upstream `devcontainers/cli` baseline.
- `spec/`: canonical upstream `devcontainers/spec` schemas and docs.
- `build/`: repo-owned compatibility guard scripts.
- `src/test/parity/`: parity fixtures and golden files for repo-owned checks.
- `docs/`: contributor and release documentation for the native CLI.

Compatibility contract: this repository targets the exact submodule revision pinned at `HEAD:upstream`.

Specification contract: schema-sensitive behavior targets the exact submodule revision pinned at `HEAD:spec`.

## Submodules

Initialize submodules before running checks or editing compatibility-sensitive code:

```bash
git submodule update --init --recursive
```

If `upstream/` or `spec/` is missing or uninitialized, run the same command again and rerun the checks.

## Local development

### Shared development and CI images

Run `devcontainer up --workspace-folder .` with Docker. The checked-in
configuration selects the prebuilt Linux amd64 or arm64 development image.
The `dev` target extends the Debian Trixie `ci` target with a non-root user
and interactive tools. Both use the exact Rust release in
`rust-toolchain.toml`, including for coverage and release builds.

If the tag has yet to be published or has expired, run `make dev-image`
from the checkout with Docker, Node and Python 3.11+ installed, then retry
`devcontainer up`. Recreate existing containers to pick up a new image.

After changing the Containerfile, `build/tools.py`, `rust-toolchain.toml`,
or the CLI's Cargo.toml or Cargo.lock, run `make update-image` and commit
the updated devcontainer.json. For a Rust upgrade also update the Rust
base image tag and multi-platform digest. CI checks that the pins agree.
Changes to Rust sources alone reuse the current toolchain images.

Actions resolves the input hash in the `devcontainer-rs-ci` and
`devcontainer-rs-dev` packages on GHCR. It uses existing indexes by digest
and builds missing targets on native runners. Pull requests never publish.
On main, both architectures must pass before tagging. After initial publication
make both packages public so contributors can pull without credentials.
The weekly retirement job keeps the newest ten matching hash pairs and
protects the current key, aliases, unmatched tags and untagged platform
manifests. Manual runs default to a dry run.

### Native development

Install rustup, Git 2.48+, curl, Python 3.11+ and Node 22.12+ with Corepack.
The CLI uses its committed Cargo.lock. Versions and checksums for downloaded
tools live in the CLI's Cargo.toml under `package.metadata.tools`.
The installer supports Linux amd64/arm64 and Apple Silicon. On Intel Macs
use the container for the full checks because the pinned cargo-deny release
has no Intel macOS binary.

```bash
git submodule update --init --recursive
make install-tools
export PATH="$PWD/target/tools:$PATH"
COREPACK_ENABLE_PROJECT_SPEC=0 corepack yarn --cwd upstream install --frozen-lockfile --modules-folder ../node_modules
make ci-checks docs-check
```

Run `make tests` before pushing. This also runs packaging and provisioning
checks and requires Docker. For focused Rust validation use the same locked
targets as CI. The coverage gate permits zero uncovered source lines.

```bash
make rust-fmt rust-clippy rust-check rust-doc rust-tests cargo-deny-check
make rust-coverage
```

Compatibility/tooling validation:

```bash
npm test
make actionlint-check
make shellcheck
```

Manual acceptance suite shape:

```bash
make acceptance-fixtures-check
```

The npm packaging checks use the upstream dependencies installed above.

Generated command reference:

```bash
npm run generate-cli-reference
```

Generated parity inventory:

```bash
npm run generate-parity-inventory
```

Enable the repository-managed pre-commit hook:

```bash
npm run install-git-hooks
```

## Upstream and spec workflow

When updating upstream compatibility baselines:

```bash
git submodule update --init --recursive
git -C upstream fetch origin
git -C upstream checkout <new-upstream-commit>
git add upstream
git rev-parse HEAD:upstream
npm run check-upstream-submodule
npm run check-upstream-compatibility
npm run check-command-matrix
npm run check-parity-inventory
npm run check-parity-harness
```

When changing schema-sensitive behavior, also verify:

```bash
git rev-parse HEAD:spec
npm run check-spec-drift
```

If a pinned submodule revision changes, update the matching generated baseline files in `docs/upstream/`.

## Contributor notes

### User documentation

The four-page user guide lives in `docs/src/` and is built with
[mdBook](https://rust-lang.github.io/mdBook/). Use the native setup above to install mdBook and lychee.
The dev container includes these tools. Update the relevant guide page alongside
behavior changes, and run `make docs-reference` after
changing command help. `make docs-check` builds the static site, checks the
reference against the compiled binary, and checks local links and anchors.
Use `make docs-serve` for a local preview.

The Documentation workflow builds pull requests and uploads `documentation-site`
for review. Pushes to `main` publish `target/site/devcontainer-rs/` through GitHub Pages. Set this
repository's Pages source to **GitHub Actions**, with no custom domain: the project
site inherits the personal site's domain at `/devcontainer-rs/`. The personal
website has its own build and does not need to fetch or copy this output.

The shared visual styling and local fonts are pinned from the website repository.
Run `node build/sync-site-brand.js <full-website-commit-sha>` to update them, then
review the preview and commit the assets with `docs/theme/site-brand.json`. Normal
builds run offline; `make docs-check` verifies the pinned files have not drifted.
Keep mdBook-specific layout and dark-mode rules in `docs/theme/custom.css`.

### Implementation notes

- Architecture, command flow, and runtime module ownership: `docs/architecture.md`
- Generated upstream command reference: `docs/upstream/command-reference.md`
- Generated parity inventory: `docs/upstream/parity-inventory.md`
- Native distribution and release notes: `docs/standalone/distribution.md`
- Runtime and compatibility guardrails: `docs/standalone/cutover.md`
