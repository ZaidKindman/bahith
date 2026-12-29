#!/usr/bin/env python3
"""Build-time resource fetcher for Bahith.

Downloads pinned PDFium binaries and Tesseract traineddata models (best + fast)
and verifies SHA-256 checksums. Never runs at application runtime.
"""
import argparse
import hashlib
import os
import platform
import shutil
import tarfile
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

PDFIUM_TAG = "chromium/8230"
TESSDATA_TAG = "4.1.0"
# Shreeshrii/tessdata_arabic (fine-tuned from Apache-2.0 tessdata_best/script/Arabic.traineddata
# to support all 10 Arabic-Indic digits ٠-٩ alongside Arabic text & Western digits 0-9).
ARA_DIGITS_COMMIT = "731b3c702f5e6a20aa72d52320c4c459cd7e16bf"
ARA_DIGITS_URL = (
    f"https://raw.githubusercontent.com/Shreeshrii/tessdata_arabic/{ARA_DIGITS_COMMIT}/ara-Amiri.traineddata"
)
ARA_DIGITS_SHA256 = "327fcc6f3dc1de20dddd452d038005bd3e2e27f8d88b4a4fe772bce4ec7b2b44"

TESSDATA_FILES = {
    "best/ara.traineddata": (ARA_DIGITS_URL, ARA_DIGITS_SHA256),
    "best/eng.traineddata": (
        f"https://raw.githubusercontent.com/tesseract-ocr/tessdata_best/{TESSDATA_TAG}/eng.traineddata",
        "8280aed0782fe27257a68ea10fe7ef324ca0f8d85bd2fd145d1c2b560bcb66ba",
    ),
    "best/osd.traineddata": (
        f"https://raw.githubusercontent.com/tesseract-ocr/tessdata_best/{TESSDATA_TAG}/osd.traineddata",
        "9cf5d576fcc47564f11265841e5ca839001e7e6f38ff7f7aacf46d15a96b00ff",
    ),
    "fast/ara.traineddata": (ARA_DIGITS_URL, ARA_DIGITS_SHA256),
    "fast/eng.traineddata": (
        f"https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/{TESSDATA_TAG}/eng.traineddata",
        "7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2",
    ),
}

PDFIUM_TARGETS = {
    "linux-x64": {
        "url": f"https://github.com/bblanchon/pdfium-binaries/releases/download/{PDFIUM_TAG}/pdfium-linux-x64.tgz",
        "tgz_sha256": "c6574db9540041abed514ec5ab51a764a281b9c36bee764b81397ac39ead63a8",
        "member": "lib/libpdfium.so",
        "dest": "libpdfium.so",
        "lib_sha256": "340067b494c56e33cd99e952cb0f35e34b66e2bc5a92681b877ea3a54162c931",
    },
    "win-x64": {
        "url": f"https://github.com/bblanchon/pdfium-binaries/releases/download/{PDFIUM_TAG}/pdfium-win-x64.tgz",
        "tgz_sha256": None,
        "member": "bin/pdfium.dll",
        "dest": "pdfium.dll",
        "lib_sha256": None,
    },
    "mac-arm64": {
        "url": f"https://github.com/bblanchon/pdfium-binaries/releases/download/{PDFIUM_TAG}/pdfium-mac-arm64.tgz",
        "tgz_sha256": None,
        "member": "lib/libpdfium.dylib",
        "dest": "libpdfium.dylib",
        "lib_sha256": None,
    },
    "mac-x64": {
        "url": f"https://github.com/bblanchon/pdfium-binaries/releases/download/{PDFIUM_TAG}/pdfium-mac-x64.tgz",
        "tgz_sha256": None,
        "member": "lib/libpdfium.dylib",
        "dest": "libpdfium.dylib",
        "lib_sha256": None,
    },
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def download(url: str, dest: Path, max_attempts: int = 6) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    last_err: Exception | None = None
    for attempt in range(1, max_attempts + 1):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "bahith-build/0.1"})
            with urllib.request.urlopen(req, timeout=120) as r, open(dest, "wb") as out:
                shutil.copyfileobj(r, out)
            return
        except (urllib.error.HTTPError, urllib.error.URLError, TimeoutError, OSError) as err:
            last_err = err
            dest.unlink(missing_ok=True)
            if attempt == max_attempts:
                break
            wait = min(3 * (2 ** (attempt - 1)), 30)
            print(f"[retry {attempt}/{max_attempts}] {url} failed ({err}); waiting {wait}s...")
            time.sleep(wait)
    raise RuntimeError(f"Failed to download {url} after {max_attempts} attempts: {last_err}")


def detect_target() -> str:
    sys_name = platform.system().lower()
    machine = platform.machine().lower()
    if sys_name == "linux":
        return "linux-x64"
    if sys_name == "windows":
        return "win-x64"
    if sys_name == "darwin":
        return "mac-arm64" if machine in ("arm64", "aarch64") else "mac-x64"
    raise RuntimeError(f"Unsupported platform: {sys_name} {machine}")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--target", default=detect_target(), choices=list(PDFIUM_TARGETS.keys()))
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parent.parent
    res = repo_root / "resources"

    # 1. Tessdata
    verified_by_sha: dict[str, Path] = {}
    for rel, (url, expected) in TESSDATA_FILES.items():
        dest = res / "tessdata" / rel
        if dest.exists() and sha256_file(dest) == expected:
            print(f"[ok] tessdata/{rel}")
            verified_by_sha[expected] = dest
            continue
        if expected in verified_by_sha:
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(verified_by_sha[expected], dest)
            print(f"[copied] tessdata/{rel}")
            continue
        print(f"[dl] tessdata/{rel}")
        download(url, dest)
        actual = sha256_file(dest)
        if actual != expected:
            dest.unlink(missing_ok=True)
            raise SystemExit(f"SHA-256 mismatch for {rel}: expected {expected}, got {actual}")
        verified_by_sha[expected] = dest
        print(f"[verified] tessdata/{rel}")

    # 2. PDFium
    cfg = PDFIUM_TARGETS[args.target]
    dest = res / "pdfium" / args.target / cfg["dest"]
    if dest.exists() and (cfg["lib_sha256"] is None or sha256_file(dest) == cfg["lib_sha256"]):
        print(f"[ok] pdfium/{args.target}/{cfg['dest']}")
    else:
        with tempfile.TemporaryDirectory() as tmp:
            tgz = Path(tmp) / "pdfium.tgz"
            print(f"[dl] {cfg['url']}")
            download(cfg["url"], tgz)
            actual_tgz = sha256_file(tgz)
            if cfg["tgz_sha256"] and actual_tgz != cfg["tgz_sha256"]:
                raise SystemExit(f"SHA-256 mismatch for pdfium tgz: {actual_tgz}")
            with tarfile.open(tgz, "r:gz") as tf:
                member = tf.extractfile(cfg["member"])
                if member is None:
                    raise SystemExit(f"Missing {cfg['member']} in pdfium archive")
                dest.parent.mkdir(parents=True, exist_ok=True)
                with open(dest, "wb") as out:
                    shutil.copyfileobj(member, out)
            if cfg["lib_sha256"]:
                actual_lib = sha256_file(dest)
                if actual_lib != cfg["lib_sha256"]:
                    dest.unlink(missing_ok=True)
                    raise SystemExit(f"SHA-256 mismatch for {dest}: {actual_lib}")
            print(f"[verified] pdfium/{args.target}/{cfg['dest']}")

    # Mirror active platform library into resources/pdfium/active/ for cross-platform Tauri bundling
    active_dir = res / "pdfium" / "active"
    if active_dir.exists():
        shutil.rmtree(active_dir)
    active_dir.mkdir(parents=True, exist_ok=True)
    shutil.copy2(dest, active_dir / cfg["dest"])
    print(f"[staged] pdfium/active/{cfg['dest']}")


if __name__ == "__main__":
    main()
