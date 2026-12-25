#!/usr/bin/env python3
"""Build a directly installable Arch Linux `.pkg.tar.zst` package from Tauri's Linux bundle.

Uses the exact `/usr` filesystem tree produced by Tauri's `.deb` bundler (plus optional
`bahith` CLI binary and licenses), generates a valid Arch `.PKGINFO`, and compresses with
`tar --zstd`. Runs on Ubuntu CI or Arch Linux without requiring `makepkg`.
"""
import argparse
import os
import shutil
import subprocess
import tarfile
import tempfile
import time
from pathlib import Path


def dir_size_bytes(root: Path) -> int:
    total = 0
    for dirpath, _, filenames in os.walk(root):
        for fn in filenames:
            p = Path(dirpath) / fn
            if not p.is_symlink():
                total += p.stat().st_size
    return total


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--version", default="0.1.0")
    parser.add_argument("--pkgrel", default="1")
    parser.add_argument("--deb-data", required=True, help="Path to Tauri deb data.tar.gz")
    parser.add_argument("--cli-bin", default=None, help="Optional path to bahith CLI binary")
    parser.add_argument("--output", required=True, help="Output .pkg.tar.zst path")
    args = parser.parse_args()

    deb_data = Path(args.deb_data).resolve()
    out_path = Path(args.output).resolve()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    repo_root = Path(__file__).resolve().parent.parent

    with tempfile.TemporaryDirectory() as tmp:
        stage = Path(tmp) / "pkg"
        stage.mkdir()

        with tarfile.open(deb_data, "r:gz") as tf:
            tf.extractall(stage, filter="tar")

        if args.cli_bin:
            cli_src = Path(args.cli_bin)
            if cli_src.exists():
                bin_dir = stage / "usr" / "bin"
                bin_dir.mkdir(parents=True, exist_ok=True)
                dst = bin_dir / "bahith"
                shutil.copy2(cli_src, dst)
                dst.chmod(0o755)

        lic_dir = stage / "usr" / "share" / "licenses" / "bahith"
        lic_dir.mkdir(parents=True, exist_ok=True)
        lic_src = repo_root / "THIRD_PARTY_LICENSES.md"
        if lic_src.exists():
            shutil.copy2(lic_src, lic_dir / "THIRD_PARTY_LICENSES.md")

        installed_size = dir_size_bytes(stage)
        builddate = int(time.time())

        pkginfo = "\n".join(
            [
                "pkgname = bahith",
                "pkgbase = bahith",
                f"pkgver = {args.version}-{args.pkgrel}",
                "pkgdesc = Bahith (باحث) — Offline Arabic & English document search with built-in OCR",
                "url = https://github.com/bahith-app/bahith",
                f"builddate = {builddate}",
                "packager = Bahith CI <ci@bahith.local>",
                f"size = {installed_size}",
                "arch = x86_64",
                "license = MIT",
                "depend = webkit2gtk-4.1",
                "depend = gtk3",
                "depend = hicolor-icon-theme",
                "provides = bahith",
                "conflict = bahith-bin",
                "",
            ]
        )
        (stage / ".PKGINFO").write_text(pkginfo, encoding="utf-8")

        entries = [".PKGINFO"] + sorted(
            p.name for p in stage.iterdir() if p.name != ".PKGINFO"
        )
        subprocess.run(
            [
                "tar",
                "--zstd",
                "--owner=0",
                "--group=0",
                "-cf",
                str(out_path),
                "-C",
                str(stage),
                *entries,
            ],
            check=True,
        )

    print(f"Built Arch package: {out_path} ({out_path.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
