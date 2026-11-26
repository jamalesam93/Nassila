# Loop run log

Append-only log of engineering-loop runs (agent or operator). Not user-facing.

Format: `YYYY-MM-DD | actor | action | outcome | notes`

---

| Date | Actor | Action | Outcome | Notes |
|------|-------|--------|---------|-------|
| 2026-07-01 | agent | Loop scaffold: `LOOP.md`, `STATE.md`, `patterns/ouroboros-registry.yaml`, `ouroboros-loop-stages.ts` | done | loop-engineering patterns adapted |
| 2026-07-01 | agent | Maktab OCR module: `src/engine/maktab/` + `docs/MAKTAB_OCR.md` | done | pdf.js tier wired; Tesseract backend stub |
| 2026-07-01 | agent | NassilaT `OUROBOROS_OPERATOR_MAP.md` — OCR plan in pipeline map | done | § Maktab OCR track |
| 2026-07-15 | agent | **Ship 1.2.0 Masdar-lite** — commit `f4b84bc`, tag `v1.2.0`, push `main` | done | 260 tests pass; installer `dist/Nassila Setup 1.2.0.exe` (~152 MB); attach on GitHub Releases (gh CLI not on machine) |
| 2026-07-17 | agent | **Ship 1.2.1 Masdar UX** — commit `402a338`, tag `v1.2.1`, push `main` | done | audit progress panel, DOI↔title manual resolve, shortcuts, icon polish |
| 2026-07-18 | agent | Lock post-1.2.1 release train through 1.3.0 | done | commit `90d1fda`; docs aligned with public ship status |
| 2026-07-20 | agent | **Ship 1.3.0 Ouroboros train** — commit `8cb97b4`, tag `v1.3.0` | done | Throughput + Evidence integrity + Raqim Repair through Sharh-lite |
| 2026-07-20 | agent | **Ship 1.3.1 Maktab OCR hardening** — commit `e91f37e`, tag `v1.3.1` | done | canvas/napi-rs packaging, IPC clone errors, Arabic OCR deferral, 50→200 soft OCR budget |
| 2026-07-21 | agent | **Ship 1.4.0 Raqim Statute** — commit `85207c6`, tag `v1.4.0` | done | legislation catalogue, statute import, Masdar chunking, preflight+, submission integrity bundle |
| 2026-07-29 | agent | **Ship 1.5.0 Raqim Web** — commit `e9d3a49` (notes), tag `v1.5.0` | done | Maktab Tier A Rust WASM, Raqim Web resolver, Wayback fallback; Sanad default → `nassila-sanad-4b` S15 (commits `968c24f`–`780b784` 2026-08-02) |
| 2026-08-03 | agent | Hygiene sweep: dead-code inventory, STATE.md refresh, Windows CI job (`package-windows` + `probe:ocr`), Tier-4 wiring, `~/.citations-style` → `~/.nassila` migration, `*.tsbuildinfo` gitignore | done | uncommitted working-tree items + README/acknowledgments commit `918db40` |
| 2026-08-03 | agent | **Split loop monolith panels** + component tests | done | `OuroborosLoopWorkspace` (~1,100) → orchestrator (~120) + `LoopEditorPane` (~370) + `LoopSourcesPanel` (~170); `LoopAuditDetail` (~580) → ~210 + `LoopVerdictUi` (~230); `SharhLitePanel` already ~140 (kept); jsdom tests `loop-workspace.test.tsx` + `sharh-lite-panel.test.tsx` added |
| 2026-09-18 | agent | **Ship 2.1.0 Maktab Arabic** — Tracks A+C GO; package.json 2.1.0 | done | Paddle PP-OCRv5 pack + probe PASS; Arabic in-text/mapping fixtures; 615 tests green; Arabic L3 still unvalidated |
| 2026-10-23 | agent | **Cut 2.1.1 Arabic OCR fidelity** | done | Line order, legacy-encoded routing, optional Indra fetch. Evidence `reports/arabic_ocr_real_holdout_20261023.md` and `E:\Antigravity Projects\NassilaAGY\ocr-ab`. FT-7c paused for budget. |
| 2026-10-24 | agent | **Indra runs in the app** | done | ONNX port on onnxruntime-node. Eight files, ~14 MB, no Python. Paddle fallback under 40 characters. Matched Python on 84 valid pages (median CER 0.067, 76 vs 74 wins). |
| 2026-10-27 | agent | **Cut 2.1.2 Arabic localization & security hardening** | done | Comprehensive Arabic UI audit, CLDR 6-form plurals, zero-dependency DIB ICO, Electron 42.11.18, PDF.js 6.4.299 with loadingTask cleanup, 0 npm audit vulnerabilities. |
| 2026-11-19 | agent | FT-7e audit follow-through | done | Skill `sanad-arabic-grounding`; numeric guard folds Arabic-Indic digits; docs at FT-7e NO-GO; blind pool reserved (not labeled); v6 draft 67 rows; Kaggle `ft7f_ansloss.ipynb` prepared, not run. No quants. |
