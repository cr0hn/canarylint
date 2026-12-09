#!/usr/bin/env python3
"""Package prebuilt target binaries for a Agentcanary GitHub release."""

import argparse
import gzip
import hashlib
import io
from pathlib import Path
import re
import shutil
import tarfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = (
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
)


def project_version():
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'^version\s*=\s*"([^"]+)"', text, re.MULTILINE)
    if not match:
        raise RuntimeError("Could not read the package version from Cargo.toml")
    return match.group(1)


def binary_path(target):
    name = "agentcanary.exe" if "windows" in target else "agentcanary"
    return ROOT / "target" / target / "release" / name


def asset_name(target, version):
    extension = ".zip" if "windows" in target else ".tar.gz"
    return f"agentcanary-v{version}-{target}{extension}"


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def add_tar_file(archive, path, name, mode):
    data = path.read_bytes()
    info = tarfile.TarInfo(name)
    info.size = len(data)
    info.mode = mode
    info.mtime = 0
    info.uid = 0
    info.gid = 0
    info.uname = ""
    info.gname = ""
    archive.addfile(info, io.BytesIO(data))


def package_target(target, output, version):
    binary = binary_path(target)
    if not binary.is_file():
        raise RuntimeError(f"Missing release binary: {binary}; build target {target} first")
    output.mkdir(parents=True, exist_ok=True)
    destination = output / asset_name(target, version)
    files = [(binary, binary.name, 0o755), (ROOT / "README.md", "README.md", 0o644), (ROOT / "LICENSE", "LICENSE", 0o644)]

    if destination.suffix == ".zip":
        with zipfile.ZipFile(destination, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
            for path, name, mode in files:
                info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = (mode & 0xFFFF) << 16
                archive.writestr(info, path.read_bytes())
    else:
        with destination.open("wb") as raw:
            with gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as compressed:
                with tarfile.open(fileobj=compressed, mode="w") as archive:
                    for path, name, mode in files:
                        add_tar_file(archive, path, name, mode)
    print(destination)


def write_checksums(output, version):
    sums_name = f"agentcanary-v{version}-SHA256SUMS.txt"
    archives = sorted(path for path in output.glob(f"agentcanary-v{version}-*") if path.is_file() and path.name != sums_name)
    if not archives:
        raise RuntimeError(f"No release archives found in {output}")
    lines = [f"{sha256(path)}  {path.name}" for path in archives]
    path = output / sums_name
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(path)


def verify(output, version):
    sums_path = output / f"agentcanary-v{version}-SHA256SUMS.txt"
    if not sums_path.is_file():
        raise RuntimeError(f"Missing checksum file: {sums_path}")
    entries = {}
    for line in sums_path.read_text(encoding="utf-8").splitlines():
        checksum, name = line.split(maxsplit=1)
        entries[name.strip()] = checksum
    for target in TARGETS:
        name = asset_name(target, version)
        archive_path = output / name
        if not archive_path.is_file():
            raise RuntimeError(f"Missing release asset: {archive_path}")
        if entries.get(name) != sha256(archive_path):
            raise RuntimeError(f"SHA-256 mismatch for {name}")
        if "windows" in target:
            with zipfile.ZipFile(archive_path) as archive:
                members = set(archive.namelist())
            if not {"agentcanary.exe", "README.md", "LICENSE"}.issubset(members):
                raise RuntimeError(f"Unexpected contents in {name}")
        else:
            with tarfile.open(archive_path, "r:gz") as archive:
                members = set(archive.getnames())
            if not {"agentcanary", "README.md", "LICENSE"}.issubset(members):
                raise RuntimeError(f"Unexpected contents in {name}")
        print(f"verified {name}")


def write_formula(destination, output, version):
    checksums = {}
    for target in ("aarch64-apple-darwin", "x86_64-apple-darwin"):
        path = output / asset_name(target, version)
        if not path.is_file():
            raise RuntimeError(f"Missing macOS asset: {path}")
        checksums[target] = sha256(path)
    destination.parent.mkdir(parents=True, exist_ok=True)
    formula = f'''class Agentcanary < Formula
  desc "Static analysis for AI agents written in Python"
  homepage "https://github.com/cr0hn/agentcanary"
  license "MIT"
  depends_on :macos

  on_arm do
    on_macos do
      url "https://github.com/cr0hn/agentcanary/releases/download/v{version}/{asset_name("aarch64-apple-darwin", version)}"
      sha256 "{checksums["aarch64-apple-darwin"]}"
    end
  end

  on_intel do
    on_macos do
      url "https://github.com/cr0hn/agentcanary/releases/download/v{version}/{asset_name("x86_64-apple-darwin", version)}"
      sha256 "{checksums["x86_64-apple-darwin"]}"
    end
  end

  def install
    bin.install "agentcanary"
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/agentcanary --version")
  end
end
'''
    destination.write_text(formula, encoding="utf-8")
    print(destination)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=TARGETS)
    parser.add_argument("--output", type=Path, default=ROOT / "dist" / "release")
    parser.add_argument("--version", default=project_version())
    parser.add_argument("--checksums", action="store_true")
    parser.add_argument("--verify", action="store_true")
    parser.add_argument("--formula", type=Path)
    parser.add_argument("--clean", action="store_true")
    args = parser.parse_args()
    output = args.output.resolve()

    if args.clean:
        shutil.rmtree(output, ignore_errors=True)
        return 0
    if args.target:
        package_target(args.target, output, args.version)
    if args.checksums:
        write_checksums(output, args.version)
    if args.verify:
        verify(output, args.version)
    if args.formula:
        write_formula(args.formula.resolve(), output, args.version)
    if not any((args.target, args.checksums, args.verify, args.formula)):
        parser.error("Choose --target, --checksums, --verify, --formula, or --clean")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
