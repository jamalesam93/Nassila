# PRODUCT.md — Nassila 3.0.0 Native

## Product Identity
- **Name:** Nassila (`نَسِيلة`)
- **Version Target:** `3.0.0` (Nassila Native — Windows Tauri v2 + in-process Rust `maktab-core`)
- **Baseline:** `2.2.0` Sanad Arabic (`2026-12-19`, shipped Electron desktop)
- **Category:** Offline-first, privacy-first bilingual (English & Arabic) scholarly manuscript grounding and bibliography workbench.

## Who It Serves
Researchers, thesis authors, journal editors, and academic reviewers working in **English, Arabic, or mixed EN/AR manuscripts** who need verifiable, submission-ready citations and source-grounded claim checks without uploading drafts to cloud LLM services.

## Core Surfaces & Jobs-to-be-Done
1. **Ouroboros Manuscript Audit Loop (`loop`)**
   - Import manuscripts (`.docx`, `.pdf`, `.md`, `.txt`) via native `maktab-core`.
   - Segment body prose, in-text citations, and reference lists with EN/AR script parity.
   - Cross-check citations against verified registry entries (`L1`/`L2`), open-access full text (`Europe PMC` / `Unpaywall`), or attached local PDFs (`L3`).
   - Run **Sanad** (`QinEmPeRoR93/nassila-sanad-7b`, local llama-server) claim-level grounding and passage verdicts (`pass`, `warn`, `fail`, `insufficient`).
   - Inspect margin-level evidence excerpts, resolve mismatches, and export audit reports (JSON / Markdown).
2. **Raqim Bibliography Workbench (`bibliography`)**
   - Import, parse, normalize, deduplicate, and verify references (RIS, BibTeX, CSL-JSON, plain text).
   - Detect missing DOIs, run registry verification, flag predatory venues, and resolve metadata conflicts.
   - Export submission-ready bibliographies formatted in target journal CSL styles.
3. **Sharh-Lite / Local Models / Settings**
   - Manage offline Sanad model runtime, storage, predatory journal list sync, notification preferences, source-fetch endpoints, and theme/locale switching.

## Non-Negotiable Product Invariants
- **100% Offline-First Assets:** All fonts, icons, CSL styles, and UI assets ship locally inside the app bundle. Zero Google Fonts or CDN dependencies.
- **Strict Bilingual & RTL Parity:** Every surface, rail, drawer, modal, menu, and status rule works identically in `dir="ltr"` (English) and `dir="rtl"` (Arabic) using CSS logical properties (`ms-*`, `me-*`, `ps-*`, `pe-*`, `border-s-*`, `border-e-*`, `text-start`, `text-end`).
- **Academic Honesty & Legibility:** Verdicts, numbers, DOIs, and source excerpts must never be hidden behind decorative flourishes, low-contrast badges, or ambiguous status icons.
- **Test & Engine Stability:** Redesign keeps all non-Maktab `src/engine/` TypeScript logic (~11k LOC) and all **679 Vitest unit tests** passing with zero behavioral regressions.
- **Sanad Contract Parity:** `sanad-grounding-v1` and `hasContradictoryNumbers` Arabic-Indic digit folding remain untouched by visual redesign.
