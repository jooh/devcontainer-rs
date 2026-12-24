"""Install checksum-pinned release binaries from Cargo package metadata."""
import argparse
import hashlib
import os
import platform
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def releases(system, machine):
    cpu = "aarch64" if machine == "arm64" else machine
    target = cpu + {"Linux": "-unknown-linux-musl", "Darwin": "-apple-darwin"}[system]
    manifest = tomllib.loads((ROOT / "cmd/devcontainer/Cargo.toml").read_text())
    return {
        name: (tool["url"].format(version=tool["version"], target=target), tool[target])
        for name, tool in manifest["package"]["metadata"]["tools"].items()
        if target in tool
    }


def extract(archive, output, checksum):
    with archive.open("rb") as file:
        if hashlib.file_digest(file, "sha256").hexdigest() != checksum:
            raise ValueError(f"Checksum mismatch for {output.name}")
    with tarfile.open(archive) as tar:
        member, = [m for m in tar if m.isfile() and Path(m.name).name == output.name]
        with tar.extractfile(member) as source, output.open("wb") as dest:
            shutil.copyfileobj(source, dest)
    output.chmod(0o755)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, default=Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "bin")
    parser.add_argument("tools", nargs="*", default=["cargo-deny", "cargo-llvm-cov", "mdbook", "lychee", "uv"])
    args = parser.parse_args()
    available = releases(platform.system(), platform.machine())
    args.bin_dir.mkdir(parents=True, exist_ok=True)
    for name in args.tools:
        if name not in available:
            parser.error(f"No pinned {name} binary for this platform")
        url, checksum = available[name]
        with tempfile.TemporaryDirectory(dir=args.bin_dir) as tmp:
            archive = Path(tmp) / "download"
            subprocess.run(["curl", "-fsSL", "--retry", "3", "--proto", "=https",
                            url, "-o", archive], check=True)
            binary = Path(tmp) / name
            extract(archive, binary, checksum)
            binary.replace(args.bin_dir / name)
            print(f"Installed {name} from {url}")


if __name__ == "__main__":
    main()
