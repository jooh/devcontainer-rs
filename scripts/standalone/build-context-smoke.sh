#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 || ! -x "$1" ]]; then
  echo "usage: $0 <standalone-binary-path> [engine]" >&2
  exit 2
fi
binary="$1"
engine="${2:-docker}"
workspace="$(mktemp -d)"
image="devcontainer-build-context-$$"
container_id=""
cleanup() {
  if [[ -n "$container_id" ]]; then
    "$engine" rm -f "$container_id" >/dev/null 2>&1 || true
  fi
  "$engine" image rm -f "$image" >/dev/null 2>&1 || true
  rm -rf "$workspace"
}
trap cleanup EXIT
mkdir -p "$workspace/.devcontainer" "$workspace/dev"
printf 'dockerfile context\n' > "$workspace/dev/start.sh"
printf 'config context\n' > "$workspace/.devcontainer/start.sh"
cat > "$workspace/dev/Dockerfile" <<'DOCKERFILE'
FROM scratch
COPY ./start.sh /start.sh
CMD ["/start.sh"]
DOCKERFILE
cp "$workspace/dev/Dockerfile" "$workspace/.devcontainer/Dockerfile"

for scenario in omitted absolute empty explicit-dot explicit-relative colocated; do
  expected='dockerfile context'
  case "$scenario" in
    omitted) build='"dockerfile":"../dev/Dockerfile"' ;;
    absolute) build="\"dockerfile\":\"$workspace/dev/Dockerfile\"" ;;
    empty) build='"dockerfile":"../dev/Dockerfile","context":""' ;;
    explicit-dot)
      build='"dockerfile":"../dev/Dockerfile","context":"."'
      expected='config context'
      ;;
    explicit-relative) build='"dockerfile":"../dev/Dockerfile","context":"../dev"' ;;
    colocated)
      build='"dockerfile":"Dockerfile"'
      expected='config context'
      ;;
  esac
  printf '{"build":{%s}}\n' "$build" > "$workspace/.devcontainer/devcontainer.json"
  "$binary" build --workspace-folder "$workspace" --image-name "$image" --docker-path "$engine"
  container_id="$("$engine" create "$image")"
  "$engine" cp "$container_id:/start.sh" "$workspace/actual"
  actual="$(cat "$workspace/actual")"
  if [[ "$actual" != "$expected" ]]; then
    echo "[$scenario] expected '$expected', got '$actual'" >&2
    exit 1
  fi
  "$engine" rm "$container_id" >/dev/null
  container_id=""
  echo "[build-context] $scenario copied from the expected context."
done
