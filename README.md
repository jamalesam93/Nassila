[![Nassila banner](docs/media/banner.png)](https://github.com/gsakkaf93/Nassila/releases/latest)

# Nassila

**Nassila** (ناسيلا) is a Windows desktop app that helps you **clean and check a reference list before you submit** — not a full reference manager, but a quality pass on citations you already have.

*Verify your references. Ground your claims.*  
*The last check before you submit — bibliography, registries, and source-backed writing.*

Import or paste your bibliography, fix common errors, verify rows against Crossref / PubMed / OpenAlex, flag predatory journals, remove duplicates, and export in thousands of [CSL](https://citationstyles.org/) styles.

| | |
|---|---|
| **Download (Windows)** | [**v2.2.0**](https://github.com/gsakkaf93/Nassila/releases/tag/v2.2.0) · [Latest release](https://github.com/gsakkaf93/Nassila/releases/latest) |
| **Sanad model (HF)** | [`nassila-sanad-7b`](https://huggingface.co/QinEmPeRoR93/nassila-sanad-7b) (**FT-7L** / v131 — sole tier, bilingual EN + AR; `DKL-5.6G` recommended default for 8 GB+ VRAM) — setup on the [website](https://nassila-web.vercel.app/en/docs/sanad-setup) |
| **Website & docs** | [nassila-web.vercel.app](https://nassila-web.vercel.app) — [How-to](https://nassila-web.vercel.app/en/docs/how-to) · [User guide](https://nassila-web.vercel.app/en/docs/user-guide) · [Changelog](https://nassila-web.vercel.app/en/changelog) |
| **Documentation (repo)** | [How-to guide](docs/HOW_TO_GUIDE.md) · [User guide](docs/USER_GUIDE.md) · [Brand](docs/BRAND.md) · [Changelog](CHANGELOG.md) |
| **License** | [MITNC-1.1](LICENSE) · source-available |

> End users: install from **Releases** ([**v2.2.0**](https://github.com/gsakkaf93/Nassila/releases/tag/v2.2.0)) or visit the [**website**](https://nassila-web.vercel.app). Developers: clone this repo and see [Getting started](#getting-started).

The name **Nassila** is coined, inspired by the idea of a **sanad** (سند): a clear chain from what you write to where it came from.

## What's new in v2.2.0 — Sanad Arabic

- **Bilingual English & Arabic L3 grounding (`nassila-sanad-7b`, FT-7L / v131):** Sole active Sanad tier on `Jais-3-7B`, superseding English-only `nassila-sanad-9b` (FT-6). **`DKL-5.6G`** (`5.60 GiB` / ~6.0 GB, bilingual ΔKL-optimized) is the recommended default for all desktop GPUs including 8 GB VRAM (with `-ctk q8_0 -ctv q8_0`), replacing uncalibrated `Q6_K`/`Q5_K_M`/`Q4_K_M`; **`Q8_0`** (~9.6 GB) is the max-precision tier; **`Q3_K_M`** is excluded.
- **`llama.cpp` desktop & server runner (`http://localhost:8080`):** Replaced legacy LM Studio and Ollama presets with `llama.cpp` (`>= b13432` for `k2-horizon` support) alongside `vLLM`, `Cloud API`, and `Custom`. Saved legacy configs migrate automatically to `llama.cpp` on startup.
- **Jais-3 `<ifm|think>` repair & token budget:** Strips Jais-3 thinking blocks before JSON parsing and raises the `sanad7b` completion budget to `max_tokens: 2048`.
- **Arabic-Indic numeral & Path B rubric parity:** Folds Arabic-Indic (`٠–٩`) and Eastern Arabic-Indic (`۰–۹`) digits before citation stripping and numeric contradiction checks (`8` vs `٨` is no longer a conflict), paired with one-clause-per-claim grounding parity.
- **Arabic UI polish:** Audited and refined Sanad setup and local-model Arabic copy and cleaned up 18 dead localization keys.

Earlier releases: [CHANGELOG.md](CHANGELOG.md) · [v2.2.0 release](https://github.com/gsakkaf93/Nassila/releases/tag/v2.2.0).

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

**Privacy:** list editing and validation work offline. Registry verification, DOI lookup, predatory-list sync, and manuscript source fetch use the network only when you run those actions.

## Highlights

| Area | Capability |
|------|------------|
| Parsing | BibTeX, RIS, CSL-JSON, plain text, URL-only webpages, DOCX/PDF reference extraction (PDF uses fast Rust WASM parser with Markdown tables & column layout) |
| Resolution | DOI, ISBN, PMID, URL → Crossref, PubMed, Open Library |
| Verification | Unified L1+L2 registry check (main-process IPC in packaged app), up to 200 rows per run |
| Integrity | Predatory/suspicious journal flags, duplicate groups with merge |
| Manuscript | Ouroboros loop: L1/L2 verify + bibliography dedupe, OA source fetch, per-source PDF attach or folder-scan attach with review, targeted re-audit, optional bilingual EN + AR Sanad L3 ([HF model](https://huggingface.co/QinEmPeRoR93/nassila-sanad-7b)) |
| Output | CSL formatting, undo/redo, dark/light mode, EN/AR UI |

## Getting started

### Prerequisites

- Node.js 20.19+ (Node 22 LTS recommended)
- npm 9+

### Install and run locally

```bash
npm install
npm run dev
```

### Build the Windows installer

```bash
npm run icon:raster   # once: generates build/icon.png
npm run build
npm run build:win     # → dist/Nassila Setup <version>.exe
```

Other targets: `npm run build:mac`, `npm run build:linux`, `npm run build:unpack` (unpacked Windows folder for testing).

### Tests

```bash
npm test
```

## Tech stack

Electron · React 19 · TypeScript · Tailwind · citeproc-js · Zustand · Vitest

## Open-source acknowledgments

Nassila is built on top of incredible open-source tools, libraries, and specifications:

| Project | Role in Nassila | License |
|---------|-----------------|---------|
| [**pdf-inspector**](https://github.com/firecrawl/pdf-inspector) | PDF text layer, layout, and Markdown tables. Born-digital pages are read here before any OCR | MIT |
| [**PaddleOCR**](https://github.com/PaddlePaddle/PaddleOCR) PP-OCRv5 | Packaged Arabic scan OCR. Also the page-level fallback when Indra cannot read a page | Apache-2.0 |
| [**ppu-paddle-ocr**](https://github.com/PT-Perkasa-Pilar-Utama/ppu-paddle-ocr) | Runs the Paddle ONNX models inside the app | MIT |
| [**ONNX Runtime**](https://github.com/microsoft/onnxruntime) | Runs the Paddle and Indra models on this machine | MIT |
| [**OpenCV.js**](https://github.com/TechStark/opencv-js) | Page resize and deskew for the Indra reader | Apache-2.0 |
| [**Indra OCR**](https://github.com/datalab-to/indra-ocr) | Optional Arabic reader. About 14 MB, downloaded from Settings, not shipped in the installer | Modified OpenRAIL-M (weights) |
| [**Tesseract.js**](https://github.com/naptha/tesseract.js) and [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast) | English and French scan OCR only (`eng`, `fra`). Arabic does not use Tesseract | Apache-2.0 |
| [**PDF.js**](https://github.com/mozilla/pdf.js) | Fallback PDF text and page raster for OCR | Apache-2.0 |
| [**Citation-js**](https://github.com/citation-js/citation-js) | Parsing BibTeX, RIS, and CSL-JSON | MIT |
| [**citeproc-js**](https://github.com/juris-m/citeproc-js) | CSL formatting for APA, IEEE, Vancouver, Chicago, and custom styles | AGPL-2.0 / CPAL-1.0 |
| [**Mammoth**](https://github.com/mwilliamson/mammoth.js) | DOCX manuscript ingest | BSD-2-Clause |
| [**CSL Styles**](https://github.com/citation-style-language/styles) | The style repository behind 10,000+ academic styles | CC-BY-SA 3.0 |
