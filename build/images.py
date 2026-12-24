"""Content addressing and retention for this repository's two development images."""
import argparse
import hashlib
import json
import re
import subprocess
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CONFIG = ROOT / ".devcontainer/devcontainer.json"
PREFIX = "ghcr.io/jooh/devcontainer-rs-"
inputs = (".devcontainer/Containerfile", "rust-toolchain.toml", "build/tools.py",
          "cmd/devcontainer/Cargo.toml", "cmd/devcontainer/Cargo.lock")


def validate_toolchain(root):
    version = tomllib.loads((root / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    base = f"FROM docker.io/library/rust:{version}-trixie@sha256:"
    if not any(line.startswith(base) for line in (root / ".devcontainer/Containerfile").read_text().splitlines()):
        raise ValueError("The Trixie image must match rust-toolchain.toml")


def image_key(root=ROOT):
    digest = hashlib.sha256()
    for path in inputs:
        digest.update(path.encode() + b"\0")
        digest.update(hashlib.sha256((root / path).read_bytes()).digest())
    return digest.hexdigest()


def resolve(ref):
    result = subprocess.run(["docker", "buildx", "imagetools", "inspect", "--raw", ref],
                            capture_output=True)
    if result.returncode:
        error = result.stderr.decode().strip()
        # Before first publication GHCR can deny anonymous token requests
        # for the whole package. Build locally without requesting credentials.
        unavailable = (ref.startswith(PREFIX) and "failed to fetch anonymous token" in error
                       and "https://ghcr.io/token?" in error and error.endswith("403 Forbidden"))
        if unavailable or error.endswith(f"{ref}: not found"):
            return ""
        raise RuntimeError(error)
    platforms = {m["platform"]["architecture"] for m in json.loads(result.stdout)["manifests"]
                 if m.get("platform", {}).get("os") == "linux"}
    if not {"amd64", "arm64"} <= platforms:
        raise RuntimeError(f"Incomplete platform index for {ref}")
    return "sha256:" + hashlib.sha256(result.stdout).hexdigest()


def prune_candidates(ci, dev, current):
    # The Packages API deletes whole versions, including all their tags.
    # Never delete untagged platform manifests or versions shared by aliases.
    def by_tag(versions):
        return {tag: v for v in versions for tag in v["metadata"]["container"]["tags"]
                if re.fullmatch("[0-9a-f]{64}", tag)}

    left, right = by_tag(ci), by_tag(dev)
    paired = sorted(left.keys() & right.keys(), key=lambda t: max(
        left[t]["created_at"], right[t]["created_at"]), reverse=True)
    return [(left[t]["id"], right[t]["id"]) for t in paired[10:]
            if t != current and all(v["metadata"]["container"]["tags"] == [t]
                                    for v in (left[t], right[t]))]


def cleanup(apply):
    def endpoint(role):
        return f"/users/jooh/packages/container/devcontainer-rs-{role}/versions"

    def versions(role):
        pages = subprocess.check_output(["gh", "api", "--paginate", "--slurp",
                                         endpoint(role) + "?per_page=100"])
        return [v for page in json.loads(pages) for v in page]

    for pair in prune_candidates(versions("ci"), versions("dev"), image_key()):
        for role, version in zip(("ci", "dev"), pair):
            path = f"{endpoint(role)}/{version}"
            print("Delete" if apply else "Would delete", path)
            if apply:
                subprocess.run(["gh", "api", "-X", "DELETE", path], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["key", "update", "check", "resolve", "cleanup"])
    parser.add_argument("--apply", action="store_true", help="enable deletion for cleanup")
    args = parser.parse_args()
    validate_toolchain(ROOT)
    key = image_key()
    config = json.loads(CONFIG.read_text())
    if args.action == "key":
        print(key)
        return
    if args.action == "update":
        config.pop("build", None)
        config["image"] = PREFIX + "dev:" + key
        CONFIG.write_text(json.dumps(config, indent="\t") + "\n")
        return
    if config.get("image") != PREFIX + "dev:" + key:
        parser.error("Stale development image. Run make update-image.")
    if args.action == "resolve":
        print("key=" + key)
        for target in ("ci", "dev"):
            print(target + "=" + resolve(PREFIX + target + ":" + key))
    if args.action == "cleanup":
        cleanup(args.apply)


if __name__ == "__main__":
    main()
