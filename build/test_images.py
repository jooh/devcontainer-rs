import hashlib
import io
import tarfile
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

from images import ROOT, validate_toolchain, resolve, image_key, inputs, prune_candidates
from tools import extract, releases


class Images(unittest.TestCase):
    def test_toolchain_matches_native_pin(self):
        validate_toolchain(ROOT)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / ".devcontainer").mkdir()
            (root / ".devcontainer/Containerfile").write_text("FROM docker.io/library/rust:stable")
            (root / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "1.0.0"')
            with self.assertRaises(ValueError):
                validate_toolchain(root)

    @patch("images.subprocess.run")
    def test_resolve(self, run):
        response = run.return_value
        response.returncode = 1
        response.stderr = b"example:tag: not found"
        self.assertEqual(resolve("example:tag"), "")
        response.stderr = (b"ERROR: failed to authorize: failed to fetch anonymous token: "
                           b"unexpected status from GET request to https://ghcr.io/token?scope=test: 403 Forbidden")
        self.assertEqual(resolve("ghcr.io/jooh/devcontainer-rs-ci:tag"), "")
        with self.assertRaises(RuntimeError):
            resolve("other.example/image:tag")
        response.stderr = b"permission denied"
        with self.assertRaises(RuntimeError):
            resolve("example:tag")
        response.returncode = 0
        response.stdout = b'{"manifests":[]}'
        with self.assertRaises(RuntimeError):
            resolve("example:tag")
        response.stdout = (b'{"manifests":[{"platform":{"os":"linux","architecture":"arm64"}},'
                           b'{"platform":{"os":"linux","architecture":"amd64"}}]}')
        self.assertEqual(resolve("example:tag"), "sha256:" + hashlib.sha256(response.stdout).hexdigest())

    def test_hash_scope(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for path in inputs:
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_bytes((ROOT / path).read_bytes())
            key = image_key(root)
            (root / "lib.rs").touch()
            self.assertEqual(image_key(root), key)
            for path in ["cmd/devcontainer/Cargo.toml", "cmd/devcontainer/Cargo.lock",
                         "rust-toolchain.toml", "build/tools.py", ".devcontainer/Containerfile"]:
                original = (root / path).read_bytes()
                (root / path).write_bytes(original + b"\n")
                self.assertNotEqual(image_key(root), key, path)
                (root / path).write_bytes(original)

    def test_retention(self):
        def version(n, *tags):
            return dict(id=n, created_at=f"2026-01-{n:02}T00:00:00Z",
                        metadata={"container": {"tags": list(tags)}})

        tags = [f"{i:064x}" for i in range(14)]
        versions = [version(i, tags[i]) for i in range(1, 12)]
        self.assertEqual(prune_candidates(versions, versions, tags[11]), [(1, 1)])
        self.assertEqual(prune_candidates(versions, versions, tags[1]), [])
        self.assertEqual(prune_candidates(versions, versions[:-1], tags[10]), [])
        versions[0] = version(1, tags[1], "stable")
        versions.extend([version(12), version(13, "unrelated")])
        self.assertEqual(prune_candidates(versions, versions, tags[11]), [])

    def test_release_matrix(self):
        for os_name in ["Linux", "Darwin"]:
            for cpu in ["x86_64", "arm64"]:
                tools = releases(os_name, cpu)
                self.assertIn("dist", tools)
                if (os_name, cpu) != ("Darwin", "x86_64"):
                    self.assertIn("cargo-deny", tools)
                for url, digest in tools.values():
                    self.assertTrue(url.startswith("https://github.com/"))
                    self.assertRegex(digest, r"^[a-f0-9]{64}$")

    def test_verified_install(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "test.tar.gz"
            out = Path(tmp) / "dist"
            with tarfile.open(archive, "w:gz") as tar:
                info = tarfile.TarInfo("release/dist")
                info.size = 4
                tar.addfile(info, io.BytesIO(b"test"))
            with self.assertRaises(ValueError):
                extract(archive, out, "0" * 64)
            self.assertFalse(out.exists())
            extract(archive, out, hashlib.sha256(archive.read_bytes()).hexdigest())
            self.assertEqual(out.read_bytes(), b"test")
