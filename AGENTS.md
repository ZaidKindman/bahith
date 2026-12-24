# Bahith (باحث): offline Arabic document search

You are building a complete desktop application from the specs in this repository.
Read every file below, in order, before writing code.

1. docs/01-product.md          what to build
2. docs/02-architecture.md     stack, modules, processes
3. docs/03-data-and-search.md  SQLite schema, Arabic normalization, search
4. docs/04-extraction-ocr.md   formats, OCR, text quality
5. docs/05-ui-ux.md            screens, Arabic strings, visual design
6. docs/06-packaging.md        offline and portable builds per OS
7. docs/07-tasks-and-tests.md  build order and definition of done

## Hard rules
- The finished app works fully offline. No network calls, telemetry, CDN fonts or runtime downloads.
- The end user installs nothing: no Tesseract, Office, Java, Python or language packs.
- Never modify, move, rename or delete the user's source files. Open them read-only.
- All UI text is Arabic, layout is RTL.
- One bad file (corrupt, encrypted, huge, crashing a parser) must never crash the app or stop indexing.
- Library APIs change. Before using a crate, check its latest stable version and real API
  (crates.io, docs.rs, the downloaded source). Do not write calls from memory and hope.
  Pin versions and commit Cargo.lock and the JS lockfile.
- No stubs, TODOs or mocked features in the delivered app.

## Way of working
- Follow the milestones in docs/07. After each one run `cargo fmt`, `cargo clippy -- -D warnings`
  and `cargo test`, fix all failures, then commit.
- Keep PROGRESS.md: what is done, what is verified and how, what is unverified and why.
- If a spec choice does not work in practice (for example a crate cannot read legacy .doc),
  use the stated fallback or the closest offline alternative, record it in DECISIONS.md, and continue.
- Never claim a platform works unless you built and ran it there.
