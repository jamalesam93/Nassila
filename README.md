[![Nassila banner](docs/media/banner.png)](https://github.com/gsakkaf93/Nassila/releases/latest)

# Nassila

**Nassila** (ناسيلا) is a native Windows desktop app (Tauri v2 + Rust) that helps you **clean and check a reference list before you submit** — not a full reference manager, but a quality pass on citations you already have.

*Verify your references. Ground your claims.*  
*The last check before you submit — bibliography, registries, and source-backed writing.*

Import or paste your bibliography, fix common errors, verify rows against Crossref / PubMed / OpenAlex, flag predatory journals, remove duplicates, and export in thousands of [CSL](https://citationstyles.org/) styles.

| | |
|---|---|
| **Download (Windows)** | [**v3.0.1**](https://github.com/gsakkaf93/Nassila/releases/tag/v3.0.1) · [Latest release](https://github.com/gsakkaf93/Nassila/releases/latest) |
| **Sanad model (HF)** | [`nassila-sanad-7b`](https://huggingface.co/QinEmPeRoR93/nassila-sanad-7b) (**FT-7L** / v131 — sole tier, bilingual EN + AR; `DKL-5.6G` recommended default for 8 GB+ VRAM) — setup on the [website](https://nassila-web.vercel.app/en/docs/sanad-setup) |
| **Website & docs** | [nassila-web.vercel.app](https://nassila-web.vercel.app) — [How-to](https://nassila-web.vercel.app/en/docs/how-to) · [User guide](https://nassila-web.vercel.app/en/docs/user-guide) · [Changelog](https://nassila-web.vercel.app/en/changelog) |
| **Documentation (repo)** | [How-to guide](docs/HOW_TO_GUIDE.md) · [User guide](docs/USER_GUIDE.md) · [Brand](docs/BRAND.md) · [Changelog](CHANGELOG.md) |
| **License** | [MITNC-1.1](LICENSE) · source-available |

> End users: install from **Releases** ([**v3.0.1**](https://github.com/gsakkaf93/Nassila/releases/tag/v3.0.1)) or visit the [**website**](https://nassila-web.vercel.app). Developers: clone this repo and see [Getting started](#getting-started).

The name **Nassila** is coined, inspired by the idea of a **sanad** (سند): a clear chain from what you write to where it came from.

## What's new in v3.0.1 — Native Stability & Audit Accuracy

- **Document Outline & Tauri v2 Polish:** Clicking Document Outline headings scrolls and highlights wrapped prose (LTR & RTL); fixed drag-and-drop Manuscript import via native bytes; routed external HTTPS links to the OS browser; fixed `Sanad 7B` popover clamping, `More → Duplicates`, `References → Select Style`, `Export plain text (.txt)`, and Arabic validation localization.
- **Rust Backend Hardening & 2.x Migration:** Async `spawn_blocking` IPC prevents UI freezes during scanned-PDF OCR; closed an allowlist gap in `maktab_load_source_artifact`; fixed `llm_chat` `/v1` URLs and deterministic `temperature: 0.0` for all Sanad GGUFs; auto-migrates Nassila 2.x `%APPDATA%\Nassila` preferences, templates, and cache into `~/.nassila`.
- **Higher EN & AR Audit Accuracy:** Filtered author-affiliation `<sup>1</sup>`, year ranges `(2022–2026)`, and place-year phrases (`in Taiz (2017)`); added support for `6.2 References`, Elsevier `**References** [1]`, Arabic `لائحة المصادر والمراجع` + category subheadings, and scientific abbreviations (`E. coli`, `spp.`).

Earlier releases: [CHANGELOG.md](CHANGELOG.md) · [v3.0.1 release](https://github.com/gsakkaf93/Nassila/releases/tag/v3.0.1) · [v3.0.0 Nassila Native](https://github.com/gsakkaf93/Nassila/releases/tag/v3.0.0).

## Who is this for?

- Students and researchers preparing a thesis or manuscript reference list  
- Anyone exporting from **Zotero**, **Mendeley**, or **EndNote** who wants validation and registry checks before submission  
- Editors who need a quick **predatory-journal** screen and **duplicate** detection on a batch of references  

## What it does

1. **Import or paste** — BibTeX, RIS, CSL-JSON, plain text, DOCX/PDF reference sections, or manager exports  
2. **Validate** — missing fields and style-specific issues (works offline)  
3. **Autocorrect** — DOI formats, capitalization, page ranges, medRxiv/bioRxiv DOI canonicalization, and more  
4. **Verify references** — one action: resolve each row to Crossref, PubMed, or OpenAlex (**L1**), then compare your metadata to the canonical record (**L2**), with safe auto-patches when registries agree (up to **200** prioritized rows per run)  
5. **Predatory journal scan** — match journal titles against bundled and updatable predatory/pseudo-journal lists  
6. **Deduplicate** and **export** — formatted bibliography in APA, IEEE, Vancouver, Chicago, Harvard, MLA, Nature (bundled), or any style from the [Zotero CSL repository](https://github.com/citation-style-language/styles)  
7. **Manuscript loop (Ouroboros)** — upload or paste a manuscript, verify cited references (L1/L2) with duplicate entries merged, fetch open-access source text, attach source PDFs individually or by scanning a whole folder (matched references re-audited only), and optional **Sanad** passage grounding (L3) — [manuscript guide](https://nassila-web.vercel.app/en/docs/manuscript)

**Privacy:** list editing and validation work offline. Registry verification, DOI lookup, predatory-list sync, manuscript source fetch, optional OCR model downloads, and update checks use the network only when you run those actions.

## Highlights

| Area | Capability |
|------|------------|
| Parsing | BibTeX, RIS, CSL-JSON, plain text, URL-only webpages, native Rust DOCX/PDF extraction (`maktab-core`) with Markdown tables, column layout, and selective Waraqa OCR |
| Resolution | DOI, ISBN, PMID, URL → Crossref, PubMed, Open Library |
| Verification | Unified L1+L2 registry check via SSRF-hardened Rust `reqwest` proxy, up to 200 rows per run |
| Integrity | Predatory/suspicious journal flags, duplicate groups with merge |
| Manuscript | Ouroboros loop: L1/L2 verify + bibliography dedupe, OA source fetch, per-source PDF attach or folder-scan attach with review, targeted re-audit, optional bilingual EN + AR Sanad L3 ([HF model](https://huggingface.co/QinEmPeRoR93/nassila-sanad-7b)) |
| Output | CSL formatting, undo/redo, light/dark Editorial Studio themes, EN/AR RTL UI |

## Getting started

### Prerequisites

- Node.js 22+ (LTS recommended)
- Rust stable toolchain (`rustc` / `cargo`) + Windows WebView2 runtime

### Install and run locally

```bash
npm install
npm run dev
```

### Build the Windows release executable

```bash
npm run build:exe     # → src-tauri/target/release/nassila-desktop.exe
npm run build         # full Tauri bundle (MSI / NSIS)
```

### Tests & quality checks

```bash
npm run lint:slop:strict
npm run typecheck
npm run lint
npm test
cargo test --manifest-path src-tauri/Cargo.toml
```

## Tech stack

Tauri v2 · Rust (`maktab-core`) · React 19 · TypeScript · Tailwind · citeproc-js · Zustand · Vitest

## Open-source acknowledgments

Nassila is built on top of incredible open-source tools, libraries, and specifications:

| Project | Role in Nassila | License |
|---------|-----------------|---------|
| [**Tauri v2**](https://v2.tauri.app/) | Native Rust desktop shell, WebView2 integration, dialogs, menus, and OS notifications | MIT / Apache-2.0 |
| [**pdf-inspector**](https://github.com/firecrawl/pdf-inspector) | Born-digital PDF text layer, layout, and Markdown tables inside `maktab-pdf` | MIT |
| [**hayro**](https://github.com/LaurenzV/hayro) | Pure-Rust on-demand PDF page rasterization for pages routed to OCR (zero PDFium/C++ DLLs) | MIT / Apache-2.0 |
| [**Waraqa**](https://huggingface.co/ieasybooks-org/waraqa) | Apache-2.0 Arabic & English ONNX OCR weights (Base pack ~25.8 MB; optional on-demand Layout & Tables pack +171 MB) | Apache-2.0 |
| [**ONNX Runtime (`ort`)**](https://github.com/pykeio/ort) | Dynamic local ONNX inference inside `maktab-ocr` | MIT / Apache-2.0 |
| [**Citation-js**](https://github.com/citation-js/citation-js) | Parsing BibTeX, RIS, and CSL-JSON | MIT |
| [**citeproc-js**](https://github.com/juris-m/citeproc-js) | CSL formatting for APA, IEEE, Vancouver, Chicago, and custom styles | AGPL-2.0 / CPAL-1.0 |
| [**CSL Styles**](https://github.com/citation-style-language/styles) | The style repository behind 10,000+ academic styles | CC-BY-SA 3.0 |
| **IBM Plex Sans / Arabic, Paper Mono, Cascadia Code** | Bundled 100% offline UI and monospace fonts | SIL OFL 1.1 |
