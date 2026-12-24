.PHONY: install-tools update-image dev-image test-images ci-checks tests \
	rust-fmt \
	rust-clippy \
	rust-check \
	rust-doc \
	docs-build \
	docs-check \
	docs-reference \
	docs-serve \
	rust-tests \
	cargo-deny-check \
	rust-coverage \
	actionlint-check \
	shellcheck \
	build-release \
	real-engine-feature-user-smoke \
	real-engine-build-context-smoke \
	real-engine-lifecycle-smoke \
	real-engine-lifecycle-smoke-docker \
	real-engine-lifecycle-smoke-podman \
	standalone-artifact-smoke \
	pypi-wheel-smoke \
	native-only-startup-contract \
	acceptance-fixtures-check \
	check-upstream-submodule \
	command-matrix-drift-check \
	check-cli-reference \
	schema-drift-check \
	parity-harness \
	no-node-runtime \
	npm-wrapper-check \
	npm-publish-script-check \
	npm-package-smoke \
	artifact-smoke-workflow-check \
	tap-check \
	homebrew-distribution-check \
	npm-publish-workflow-check \
	parity-artifact-tests \
	check-parity-inventory \
	check-cli-metadata \
	check-compatibility-dashboard \
	check-upstream-test-coverage \
	check-devcontainer-config \
	devcontainer-provision-smoke \
	upstream-compatibility

RUST_MANIFEST := cmd/devcontainer/Cargo.toml
RELEASE_BINARY := ./cmd/devcontainer/target/release/devcontainer
CARGO_LLVM_COV ?= cargo llvm-cov
MDBOOK ?= mdbook
LYCHEE ?= lychee
ACTIONLINT := uv tool run --from actionlint-py actionlint
SHELLCHECK := uv tool run --from shellcheck-py shellcheck
SHELLCHECK_FILES := $(shell git ls-files -- '*.sh' '.githooks/pre-commit' ':(exclude)upstream/**' ':(exclude)spec/**' ':(exclude)target/**' ':(exclude)node_modules/**')

tests: test-images rust-fmt rust-tests rust-clippy rust-check rust-doc rust-coverage cargo-deny-check actionlint-check shellcheck build-release standalone-artifact-smoke pypi-wheel-smoke native-only-startup-contract acceptance-fixtures-check check-upstream-submodule command-matrix-drift-check check-cli-reference schema-drift-check parity-harness no-node-runtime npm-wrapper-check npm-publish-script-check npm-package-smoke artifact-smoke-workflow-check tap-check homebrew-distribution-check npm-publish-workflow-check parity-artifact-tests check-parity-inventory check-cli-metadata check-compatibility-dashboard check-upstream-test-coverage check-devcontainer-config devcontainer-provision-smoke upstream-compatibility docs-check

rust-fmt:
	cargo fmt --manifest-path $(RUST_MANIFEST) --all -- --check

rust-clippy:
	cargo clippy --manifest-path $(RUST_MANIFEST) --locked --all-targets --all-features -- -D warnings

rust-check:
	cargo check --manifest-path $(RUST_MANIFEST) --locked --all-targets --all-features

rust-doc:
	cargo doc --manifest-path $(RUST_MANIFEST) --locked --no-deps --document-private-items

docs-reference:
	cargo build --manifest-path $(RUST_MANIFEST) --locked
	node build/generate-native-cli-reference.js

docs-build:
	$(MDBOOK) build docs

docs-check: docs-build
	node build/sync-site-brand.js --check
	cargo build --manifest-path $(RUST_MANIFEST) --locked
	node build/generate-native-cli-reference.js --check
	$(LYCHEE) --offline --include-fragments --no-progress --no-ignore --root-dir '$(abspath target/site)' 'target/site/devcontainer-rs/**/*.html'

docs-serve:
	$(MDBOOK) serve docs --open

rust-tests:
	cargo test --manifest-path $(RUST_MANIFEST) --locked

cargo-deny-check:
	cargo deny --manifest-path $(RUST_MANIFEST) check -A license-not-encountered

rust-coverage:
	$(CARGO_LLVM_COV) --manifest-path $(RUST_MANIFEST) --locked --all-features --workspace --show-missing-lines --fail-uncovered-lines 0

actionlint-check:
	$(ACTIONLINT) .github/workflows/*.yml

shellcheck:
	$(SHELLCHECK) $(SHELLCHECK_FILES)

build-release:
	cargo build --release --manifest-path $(RUST_MANIFEST) --locked

real-engine-feature-user-smoke: build-release
	./scripts/standalone/feature-user-smoke.sh $(RELEASE_BINARY)

real-engine-build-context-smoke: build-release
	./scripts/standalone/build-context-smoke.sh $(RELEASE_BINARY)

real-engine-lifecycle-smoke: real-engine-lifecycle-smoke-docker real-engine-lifecycle-smoke-podman

real-engine-lifecycle-smoke-docker: build-release
	./scripts/standalone/build-context-smoke.sh $(RELEASE_BINARY)
	./scripts/standalone/real-engine-smoke.sh $(RELEASE_BINARY)
	./scripts/standalone/feature-user-smoke.sh $(RELEASE_BINARY)

real-engine-lifecycle-smoke-podman: build-release
	./scripts/standalone/build-context-smoke.sh $(RELEASE_BINARY) podman
	./scripts/standalone/real-engine-smoke.sh $(RELEASE_BINARY) --docker-path podman --docker-compose-path podman-compose
	./scripts/standalone/feature-user-smoke.sh $(RELEASE_BINARY) podman

standalone-artifact-smoke: build-release
	./scripts/standalone/smoke.sh $(RELEASE_BINARY)

pypi-wheel-smoke:
	./scripts/standalone/pypi-wheel-smoke.sh

native-only-startup-contract:
	node build/check-native-only.js

acceptance-fixtures-check:
	node build/check-acceptance-fixtures.js

check-upstream-submodule:
	node build/check-upstream-submodule.js

command-matrix-drift-check:
	node build/generate-command-matrix.js --check

check-cli-reference:
	node build/generate-cli-reference.js --check

schema-drift-check:
	node build/check-spec-drift.js

parity-harness:
	node build/check-parity-harness.js

no-node-runtime:
	node build/check-no-node-runtime.js

npm-wrapper-check:
	node --test build/test-npm-wrapper.js

npm-publish-script-check:
	node --test build/test-publish-npm-packages.js

npm-package-smoke:
	node --test build/test-npm-package-smoke.js
	node build/check-npm-packages.js

artifact-smoke-workflow-check:
	node build/check-artifact-smoke-workflows.js

tap-check:
	npm --prefix tap test

homebrew-distribution-check:
	node build/check-homebrew-distribution.js

npm-publish-workflow-check:
	node build/check-npm-publish-workflow.js

parity-artifact-tests:
	node --test build/test-parity-artifacts.js

check-parity-inventory:
	node build/generate-parity-inventory.js --check

check-cli-metadata:
	node build/generate-cli-metadata.js --check

check-compatibility-dashboard:
	node build/generate-compatibility-dashboard.js --check

check-upstream-test-coverage:
	node build/check-upstream-test-coverage.js

check-devcontainer-config:
	node build/check-devcontainer-config.js
	python3 build/images.py check

devcontainer-provision-smoke: build-release
	./scripts/standalone/devcontainer-provision-smoke.sh $(RELEASE_BINARY)

upstream-compatibility:
	node build/check-upstream-compatibility.js

install-tools:
	python3 build/tools.py --bin-dir target/tools

update-image:
	python3 build/images.py update

dev-image: check-devcontainer-config
	docker build --target dev -f .devcontainer/Containerfile -t "$$(node -p 'require("./.devcontainer/devcontainer.json").image')" .

test-images:
	python3 -B -m unittest discover -s build -p test_images.py

ci-checks: test-images check-devcontainer-config actionlint-check shellcheck rust-fmt rust-clippy rust-check rust-doc rust-tests cargo-deny-check rust-coverage native-only-startup-contract command-matrix-drift-check parity-artifact-tests check-parity-inventory check-upstream-test-coverage schema-drift-check parity-harness no-node-runtime
