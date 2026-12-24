# Packaging

One build per OS. There is no single file that runs on all three.

## Data location
If a file named `portable.flag` exists beside the executable (beside the .AppImage or .app),
store the database, logs and webview data in `bahith-data/` there. Otherwise use the OS app-data
directory. If the portable location is read-only, fall back to app data and say so.
For indexed folders on the same drive as the app, also store the path relative to the app so the
index survives a change of drive letter or mount point.

## Windows 10/11 x64
- MSVC with `+crt-static` (no Visual C++ Redistributable needed).
- Artifacts:
  1. NSIS setup with the WebView2 offline installer (`webviewInstallMode: offlineInstaller`).
  2. Portable zip using the system WebView2.
  3. Portable-full zip that also contains a Fixed Version WebView2 runtime in `webview2/`;
     at startup, before creating the window, set WEBVIEW2_BROWSER_EXECUTABLE_FOLDER to it.
     Check Microsoft's current rules for fixed-version runtimes used by unpackaged apps
     (folder permissions on NTFS under Windows 10, no network paths).
- Portable zip 2 must show a readable Arabic message box if WebView2 is missing.

## Linux x86_64
- AppImage, built on the oldest practical base (Ubuntu 22.04) for glibc compatibility. Also a .deb.
- Test FUSE-less launch (`--appimage-extract-and-run`) and document it.
- FAT32/exFAT drives often do not allow execution: the README must say to copy to the disk first.

## macOS
- .dmg for aarch64 and x86_64; bundle libpdfium inside the .app and ad-hoc sign everything.
- Without an Apple Developer ID and notarization, Gatekeeper warns or blocks. Document the
  "Open Anyway" steps in Arabic. Do not claim it opens without warnings.

## Resources
Fetch PDFium (bblanchon/pdfium-binaries, pinned release) and tessdata files with a build script
that verifies SHA-256. Downloads happen at BUILD time only.

## CI
.github/workflows/release.yml: matrix for Windows, Linux, macOS arm64 and x86_64; runs tests,
builds all artifacts, uploads them. Also write BUILD.md with the manual steps for each OS in case
CI cannot be used.

## User guide
README-AR.md: one page, in Arabic, how to run from a flash drive on each OS. Warn that the saved
index contains the text of the documents and should be protected like the documents themselves.
