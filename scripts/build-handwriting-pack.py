#!/usr/bin/env python3
"""Build a self-contained offline Handwriting Pack (.zip) for Bahith.

Bundles:
  - Minimal MIT-licensed llama.cpp multimodal runtime (`llama-mtmd-cli` + required libs)
  - Apache-2.0 Nuqta-Arabic-OCR-0.8B GGUF weights (`Q4_K_M` + `mmproj-f16`)
  - `manifest.json` validated by Bahith's `import_handwriting_pack_zip`

Never runs at application runtime; end users import the resulting `.zip` once offline
from Bahith Settings without installing anything else.
"""
import argparse
import json
import os
import shutil
import tarfile
import tempfile
import time
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

LLAMA_TAG = "b13837"
NUQTA_REPO = "SalahALHaismawi/Nuqta-Arabic-OCR-0.8B-GGUF"
NUQTA_MODEL_FILE = "nuqta-ocr-0.8b-Q4_K_M.gguf"
NUQTA_MMPROJ_FILE = "nuqta-ocr-0.8b-mmproj-f16.gguf"

NUQTA_BASE_URL = f"https://huggingface.co/{NUQTA_REPO}/resolve/main"
RUNTIME_URLS = {
    "linux-x64": (
        f"https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_TAG}/llama-{LLAMA_TAG}-bin-ubuntu-x64.tar.gz",
        "tar.gz",
        "runtime/llama-mtmd-cli",
    ),
    "windows-x64": (
        f"https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_TAG}/llama-{LLAMA_TAG}-bin-win-cpu-x64.zip",
        "zip",
        "runtime/llama-mtmd-cli.exe",
    ),
}

DEFAULT_PROMPT = (
    "Transcribe the Arabic text in this image exactly as written. "
    "Include only the diacritics (tashkeel) that are visible in the image."
)


def download(url: str, dest: Path, max_attempts: int = 6) -> None:
    if dest.exists() and dest.stat().st_size > 0:
        print(f"[cache] {dest.name} ({dest.stat().st_size / 1024 / 1024:.1f} MB)")
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    last_err: Exception | None = None
    for attempt in range(1, max_attempts + 1):
        try:
            print(f"[dl] {url}")
            req = urllib.request.Request(url, headers={"User-Agent": "bahith-pack-builder/0.1"})
            with urllib.request.urlopen(req, timeout=300) as r, open(dest, "wb") as out:
                shutil.copyfileobj(r, out, length=1 << 20)
            print(f"[ok] {dest.name} ({dest.stat().st_size / 1024 / 1024:.1f} MB)")
            return
        except (urllib.error.HTTPError, urllib.error.URLError, TimeoutError, OSError) as err:
            last_err = err
            dest.unlink(missing_ok=True)
            if attempt == max_attempts:
                break
            wait = min(4 * (2 ** (attempt - 1)), 30)
            print(f"[retry {attempt}/{max_attempts}] failed ({err}); waiting {wait}s...")
            time.sleep(wait)
    raise RuntimeError(f"Failed to download {url}: {last_err}")


def stage_linux_runtime(archive_path: Path, out_dir: Path) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    keep_prefixes = (
        "llama-mtmd-cli",
        "libllama.so",
        "libllama-common.so",
        "libmtmd.so",
        "libggml.so",
        "libggml-base.so",
        "libggml-cpu-",
        "LICENSE",
    )
    with tempfile.TemporaryDirectory() as tmp:
        with tarfile.open(archive_path, "r:gz") as tf:
            tf.extractall(tmp)
        tmp_root = Path(tmp)
        # Find directory containing llama-mtmd-cli
        bin_path = next(tmp_root.rglob("llama-mtmd-cli"), None)
        if bin_path is None:
            raise RuntimeError("llama-mtmd-cli not found in Linux runtime archive")
        src_dir = bin_path.parent
        # Dereference symlinks so the pack works even on FAT32/exFAT flash drives
        needed_names = [
            "llama-mtmd-cli",
            "libllama.so.1",
            "libllama-common.so.1",
            "libmtmd.so.1",
            "libggml.so.1",
            "libggml-base.so.1",
            "LICENSE",
        ]
        for entry in src_dir.iterdir():
            name = entry.name
            if name in needed_names or (name.startswith("libggml-cpu-") and name.endswith(".so")):
                real = entry.resolve()
                if real.is_file():
                    dest = out_dir / name
                    shutil.copy2(real, dest)
                    if name == "llama-mtmd-cli":
                        os.chmod(dest, 0o755)
        # Fallback check if any keep_prefixes weren't matched by .so.1
        if not (out_dir / "llama-mtmd-cli").is_file():
            raise RuntimeError("Failed to stage llama-mtmd-cli")
        _ = keep_prefixes


def stage_windows_runtime(archive_path: Path, out_dir: Path) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(archive_path, "r") as zf:
        for info in zf.infolist():
            if info.is_dir():
                continue
            base = Path(info.filename).name
            low = base.lower()
            if (
                low == "llama-mtmd-cli.exe"
                or low.endswith(".dll")
                or low.startswith("license")
            ):
                # Skip unrelated server/bench/quantize/cli-impl helper DLLs
                if any(
                    skip in low
                    for skip in ("server", "bench", "quantize", "perplexity", "rpc", "-impl.dll")
                ):
                    continue
                dest = out_dir / base
                with zf.open(info, "r") as src, open(dest, "wb") as dst:
                    shutil.copyfileobj(src, dst)
    if not (out_dir / "llama-mtmd-cli.exe").is_file():
        raise RuntimeError("llama-mtmd-cli.exe not found in Windows runtime archive")


def write_zip_file(zf: zipfile.ZipFile, src: Path, arcname: str, compress: bool) -> None:
    info = zipfile.ZipInfo(arcname)
    st = src.stat()
    info.compress_type = zipfile.ZIP_DEFLATED if compress else zipfile.ZIP_STORED
    info.external_attr = (st.st_mode & 0xFFFF) << 16
    with open(src, "rb") as f:
        zf.writestr(info, f.read())


def main() -> None:
    parser = argparse.ArgumentParser(description="Build Bahith Offline Handwriting Pack (.zip)")
    parser.add_argument("--target", required=True, choices=list(RUNTIME_URLS.keys()))
    parser.add_argument("--cache-dir", default="handwriting-cache")
    parser.add_argument("--output", required=True)
    args = parser.parse_args()

    cache_dir = Path(args.cache_dir).resolve()
    cache_dir.mkdir(parents=True, exist_ok=True)

    rt_url, rt_kind, runtime_rel = RUNTIME_URLS[args.target]
    rt_archive = cache_dir / Path(rt_url).name
    model_path = cache_dir / NUQTA_MODEL_FILE
    mmproj_path = cache_dir / NUQTA_MMPROJ_FILE
    model_license = cache_dir / "NUQTA-LICENSE"

    download(rt_url, rt_archive)
    download(f"{NUQTA_BASE_URL}/{NUQTA_MODEL_FILE}", model_path)
    download(f"{NUQTA_BASE_URL}/{NUQTA_MMPROJ_FILE}", mmproj_path)
    download(f"{NUQTA_BASE_URL}/LICENSE", model_license)

    manifest = {
        "schema_version": 1,
        "pack_id": f"nuqta-arabic-ocr-0.8b-q4-{args.target}",
        "display_name": "حزمة نقطة العربية لخط اليد والمخطوطات (Nuqta 0.8B Q4)",
        "platform": args.target,
        "runtime_bin": runtime_rel,
        "model_file": f"model/{NUQTA_MODEL_FILE}",
        "mmproj_file": f"model/{NUQTA_MMPROJ_FILE}",
        "prompt": DEFAULT_PROMPT,
        "ctx_size": 8192,
        "image_max_tokens": 4096,
        "max_image_pixels": 2400000,
    }

    out_zip = Path(args.output).resolve()
    out_zip.parent.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory() as stage_tmp:
        stage = Path(stage_tmp)
        rt_stage = stage / "runtime"
        if rt_kind == "tar.gz":
            stage_linux_runtime(rt_archive, rt_stage)
        else:
            stage_windows_runtime(rt_archive, rt_stage)

        manifest_file = stage / "manifest.json"
        manifest_file.write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")

        prefix = f"bahith-handwriting-pack-{args.target}"
        print(f"[zip] Writing {out_zip} ...")
        with zipfile.ZipFile(out_zip, "w", allowZip64=True) as zf:
            write_zip_file(zf, manifest_file, f"{prefix}/manifest.json", compress=True)
            write_zip_file(zf, model_license, f"{prefix}/model/LICENSE", compress=True)
            for rt_file in sorted(rt_stage.iterdir()):
                if rt_file.is_file():
                    write_zip_file(zf, rt_file, f"{prefix}/runtime/{rt_file.name}", compress=True)
            # Store GGUF weights uncompressed for instant extraction on end-user machines
            zf.write(model_path, f"{prefix}/model/{NUQTA_MODEL_FILE}", compress_type=zipfile.ZIP_STORED)
            zf.write(mmproj_path, f"{prefix}/model/{NUQTA_MMPROJ_FILE}", compress_type=zipfile.ZIP_STORED)

    print(f"[done] {out_zip} ({out_zip.stat().st_size / 1024 / 1024:.1f} MB)")


if __name__ == "__main__":
    main()
