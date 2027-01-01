# AGENT.md — cert-gen Development & Release Guidelines

## 1. Project Overview

- **Name**: `cert-gen`
- **Goal**: A zero-install, Windows Portable desktop application that lets non-IT colleagues batch-generate event certificates from a template image and a participant list.
- **Language & Stack**: Rust (2021 edition), `eframe`/`egui`, `rfd`, `image`, `imageproc`, `ab_glyph`, `calamine`, `zip`, `printpdf` (`embedded_images`), `serde`/`serde_json`, `anyhow`.
- **Target OS**: Windows 10/11 (`x86_64`), offline portable `.exe`.

## 2. Architecture & Module Responsibilities

Keep code modular and strictly separated by concern:

- `src/main.rs` — Entry point; hides Windows console window in release builds (`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`).
- `src/app.rs` — `eframe`/`egui` GUI, Chinese UI font loading, left control panel, right drag-and-drop live preview, progress feedback, and "Open Output Folder" button (`explorer`).
- `src/config.rs` — `AppConfig` serialization/deserialization stored in `config.json` next to `std::env::current_exe()` (never rely on relative CWD or temp dirs).
- `src/io.rs` — Participant name ingestion (`.xlsx` via `calamine` + plain-text copy-paste, one name per line) and Windows filename sanitization (`< > : " / \ | ? *`).
- `src/renderer.rs` — Font loading (`.ttf`, `.otf`, `.ttc` index 0), text width measurement, auto-shrinking long names to fit `max_text_width`, centered rendering, and exports (ZIP of PNGs + merged multi-page PDF at 300 DPI).

## 3. Non-Negotiable Technical & UX Rules

1. **Non-IT Friendly UX**:
   - Never require users to enter raw X/Y pixel coordinates manually; always provide visual drag-and-drop positioning on the preview image.
   - Store positions as normalized ratios (`0.0..=1.0`) so exports stay accurate across Windows 100%/125%/150% DPI scaling and different template resolutions.
   - Support direct copy-paste from Excel into a multi-line text box to avoid CSV encoding issues (Big5 vs. UTF-8).
   - Provide both output modes: Merged multi-page PDF (for bulk printing) and ZIP of individual PNGs (prefixed with index `001_Name.png` to avoid duplicate name collisions).
2. **Windows CJK Font Handling**:
   - Default to `C:\Windows\Fonts\msjhbd.ttc` (Microsoft JhengHei Bold) with fallback or user-selectable `.ttf`/`.ttc` files.
   - Load a CJK font into `egui_ctx.set_fonts(...)` at startup so Traditional Chinese UI labels never render as tofu boxes (`□□□`).
3. **Portable Build Hygiene**:
   - Keep `Cargo.toml` `[profile.release]` optimized for size (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `strip = true`, `panic = "abort"`).
   - Avoid adding external runtime dependencies (DLLs, Python, WebView installers).
4. **Error Handling**:
   - Surface user-friendly Traditional Chinese error messages in the UI instead of panicking or printing only to `stderr` (since the console window is hidden in release mode).

## 4. Verification Before Every Commit

Run and ensure all checks pass before committing:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Minimum unit tests required in `src/io.rs` and `src/renderer.rs`:

- Filename sanitization for Windows illegal characters and empty strings.
- Multi-line text parsing (trimming whitespace, skipping empty lines).
- Auto-scaling math for long Chinese/English mixed names.

## 5. Git Version Control & Release Workflow

- **Versioning**: Semantic Versioning (`vMAJOR.MINOR.PATCH`). Always keep `Cargo.toml` version strictly in sync with the Git release tag (e.g., `version = "0.1.0"` ↔ tag `v0.1.0`).
- **Branching**:
  - `main`: Always buildable and passing CI.
  - Feature/fix work: `feat/<topic>` or `fix/<topic>`, merged back into `main`.
- **Commit Format (Conventional Commits)**:
  - `feat: ...` (new features)
  - `fix: ...` (bug fixes)
  - `ci: ...` (GitHub Actions / build workflow)
  - `docs: ...` (README / AGENT.md)
  - `chore(release): bump version to vX.Y.Z`
- **CI/CD (`.github/workflows/release.yml`)**:
  - On push/PR to `main`: run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` on `windows-latest`.
  - On push tag `v*.*.*`: verify tag matches `Cargo.toml` version, run `cargo build --release --locked`, package `dist/cert-gen-<tag>-windows-x64.exe` and `.zip`, and publish a GitHub Release with auto-generated release notes.

## 6. Safety & Confirmation Rules for the Agent

- Do not force-push to `main` or delete existing Git tags/releases without explicit user confirmation.
- Do not push commits or release tags to remote automatically until the user confirms the remote repository URL and version number.
- Never commit generated output certificates, large private templates, personal participant lists (`.xlsx`/`.csv`), `target/`, or local `config.json` (ensure all are listed in `.gitignore`).
