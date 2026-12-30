# Third-Party Licenses

Bahith links only permissive, non-copyleft libraries (no GPL/AGPL dependencies, no Kreuzberg 4.x packages).

## Bundled Native Libraries & Models
| Component | Version | License |
|---|---|---|
| PDFium (`bblanchon/pdfium-binaries`) | `chromium/8230` | BSD-3-Clause / Apache-2.0 |
| Tesseract OCR (statically built via `xberg-tesseract`) | 5.x | Apache-2.0 |
| Leptonica (statically built via `xberg-tesseract`) | 1.8x | BSD-2-Clause |
| Tesseract `tessdata_best` & `tessdata_fast` (`eng`, `osd`) | `4.1.0` | Apache-2.0 |
| Arabic Tesseract LSTM (`Shreeshrii/tessdata_arabic` `ara-Amiri.traineddata`, fine-tuned from `tessdata_best/script/Arabic.traineddata` for full `٠-٩` Arabic-Indic digit support) | commit `731b3c7` | Apache-2.0 (derived from `tessdata_best`) |
| SQLite (bundled amalgamation via `rusqlite`) | 3.x | Public Domain |

## Optional Separate Offline Pack (Not Bundled in Base Installer)
| Component | Version | License |
|---|---|---|
| `llama.cpp` (`llama-mtmd-cli` prebuilt CPU runtime) | `b13837` | MIT |
| `Nuqta-Arabic-OCR-0.8B-GGUF` (`SalahALHaismawi`) | `0.8B Q4_K_M` | Apache-2.0 |

## Bundled Fonts
| Font | License |
|---|---|
| IBM Plex Sans Arabic (`@fontsource/ibm-plex-sans-arabic`) | SIL Open Font License 1.1 (OFL-1.1) |
| Noto Naskh Arabic (`@fontsource/noto-naskh-arabic`) | SIL Open Font License 1.1 (OFL-1.1) |

## Direct Rust Crates
| Crate | Version | License |
|---|---|---|
| `rusqlite` | 0.44.0 | MIT |
| `pdfium-render` | 0.9.8 | MIT OR Apache-2.0 |
| `xberg` | 1.5.5 | MIT |
| `xberg-tesseract` | 1.5.5 | MIT |
| `calamine` | 0.40.0 | MIT |
| `zip` | 9.10.1 | MIT |
| `quick-xml` | 0.43.0 | MIT |
| `chardetng` | 1.0.0 | Apache-2.0 OR MIT |
| `encoding_rs` | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause |
| `walkdir` | 3.1.1 | Unlicense OR MIT |
| `blake3` | 1.8.9 | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception |
| `image` | 0.25.10 | MIT OR Apache-2.0 |
| `kamadak-exif` | 0.6.2 | BSD-2-Clause |
| `unicode-normalization` | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| `serde` / `serde_json` | 1.0.230 / 1.0.157 | MIT OR Apache-2.0 |
| `thiserror` | 2.0.24 | MIT OR Apache-2.0 |
| `tracing` | 0.1.45 | MIT |
| `tokio` | 1.x | MIT |
| `clap` | 4.6.10 | MIT OR Apache-2.0 |
| `tauri` | 2.13.1 | Apache-2.0 OR MIT |
| `tauri-plugin-dialog` | 2.9.0 | Apache-2.0 OR MIT |
| `tauri-plugin-opener` | 2.7.3 | Apache-2.0 OR MIT |
| `dirs` | 6.0.0 | MIT OR Apache-2.0 |
| `notify` | 9.0.1 | CC0-1.0 |
| `base64` | 0.23.1 | MIT OR Apache-2.0 |

## Direct JavaScript Packages
| Package | License |
|---|---|
| `svelte` | MIT |
| `@sveltejs/vite-plugin-svelte` | MIT |
| `vite` | MIT |
| `typescript` | Apache-2.0 |
| `@tauri-apps/api`, `plugin-dialog`, `plugin-opener` | MIT OR Apache-2.0 |
