# Building Bahith (باحث)

All downloads (PDFium binaries, Tesseract `tessdata_best` + `tessdata_fast` models, Rust crates, and npm packages) happen at **build time only**. The resulting application runs 100% offline with nothing for the end user to install.

## Prerequisites (All Platforms)
- Rust stable toolchain (tested with Rust 1.100+)
- CMake, C/C++ compiler (GCC/Clang on Linux/macOS, MSVC Build Tools on Windows) — required to statically compile Tesseract and Leptonica from source via `xberg-tesseract`
- Node.js 20+ and npm
- Python 3 (for `scripts/fetch-resources.py`)
- Tauri CLI v2 (`cargo install tauri-cli --version "^2" --locked`)

## 1. Fetch Build-Time Resources
Run once per target platform (verifies SHA-256 checksums):
```bash
python3 scripts/fetch-resources.py --target linux-x64   # or win-x64, mac-arm64, mac-x64
```

## 2. Build Frontend & Run Tests
```bash
npm ci
npm run check
npm run build
OMP_THREAD_LIMIT=1 cargo test --workspace
```

## 3. Platform Packaging

### Linux x86_64 (AppImage + `.deb`)
Build on Ubuntu 22.04 (or equivalent glibc <= 2.35 base) for maximum portability:
```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev patchelf cmake ninja-build
python3 scripts/fetch-resources.py --target linux-x64
cargo tauri build
```
Artifacts appear in `target/release/bundle/appimage/` and `target/release/bundle/deb/`.
To test launching without FUSE:
```bash
./target/release/bundle/appimage/Bahith_*.AppImage --appimage-extract-and-run
```

### Windows 10/11 x64
`.cargo/config.toml` enables `+crt-static` for `x86_64-pc-windows-msvc` so no Visual C++ Redistributable is required.
1. **NSIS Offline Installer** (bundles WebView2 offline installer):
   ```powershell
   python scripts/fetch-resources.py --target win-x64
   cargo tauri build --config src-tauri/tauri.windows.conf.json
   ```
2. **Portable Zip** (uses system WebView2):
   Place `bahith-app.exe`, `portable.flag`, `pdfium/pdfium.dll`, and `tessdata/{best,fast}/` in one folder and zip it.
3. **Portable-Full Zip** (with Fixed Version WebView2 runtime):
   - Download the Microsoft Edge WebView2 **Fixed Version** x64 `.cab` from Microsoft and extract it into `webview2/` beside `bahith-app.exe`.
   - At startup (before creating the window), `bahith-app.exe` automatically sets `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` to `webview2/`.
   - **Microsoft Fixed Version rules**: On Windows 10/11, the `webview2/` folder must reside on a local NTFS drive with standard read/execute permissions (not a UNC network share).

### macOS 11+ (Apple Silicon & Intel)
```bash
# Apple Silicon
python3 scripts/fetch-resources.py --target mac-arm64
cargo tauri build --target aarch64-apple-darwin --config src-tauri/tauri.macos-arm64.conf.json

# Intel x86_64
python3 scripts/fetch-resources.py --target mac-x64
cargo tauri build --target x86_64-apple-darwin --config src-tauri/tauri.macos-x64.conf.json
```
Both configs bundle `libpdfium.dylib` and `tessdata/` inside `.app` and apply ad-hoc signing (`codesign --force --deep --sign -`). Without an Apple Developer ID and notarization, macOS Gatekeeper will warn on first launch (documented in `README-AR.md`).

## Development CLI
```bash
cargo run -p bahith-cli -- index /path/to/folder
cargo run -p bahith-cli -- search /path/to/folder "المستودع"
cargo run -p bahith-cli -- export /path/to/folder "المستودع" /path/to/output
cargo run -p bahith-cli -- failed /path/to/folder
```
