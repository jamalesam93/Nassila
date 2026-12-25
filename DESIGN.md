# DESIGN.md — Nassila 3.0.0 ("Editorial Studio" — Direction C)

> Selected by the owner from `nassila-3-0-design-concepts.html` (**Direction C — Editorial Studio**), replacing the earlier monospace-everywhere layout. Enforced by `scripts/sloplint.mjs` (`npm run lint:slop:strict`, adapted from `Nutlope/hallmark`).

## 1. Design Philosophy
- **Calm Editorial Studio:** Modern, unhurried writing and research environment (Bear / Readwise / Linear restraint) with progressive disclosure — tools appear where and when they are needed, never stacked as repeating banners.
- **Zero Redundant Chrome:** No permanent tip banners, no 3-line intro walls, no empty 58% right column. The Sanad grounding bar is collapsed into one header pill (`Sanad 7B`), and the Evidence Inspector slides open **only when a source, table row, or visual card is clicked**.
- **Built for Tables & Visuals:** Segmented top switcher gives manuscripts, **Sources table** (data grid + visual audit proportion bar), and **Visuals & tables** (Shahid multimodal gallery) equal first-class citizenship.

## 2. Typography (100% Offline, SIL OFL 1.1)
Bundled in `src/renderer/assets/fonts/`:
- **UI Chrome & Prose (`--font-sans`, `--font-prose`):**
  - English: **`IBM Plex Sans`** (`400`, `500`, `600`, `700` Latin + Latin-ext)
  - Arabic: **`IBM Plex Sans Arabic`** (`400`, `500`, `600`, `700`, metric-aligned via `size-adjust: 98.6%`)
  - Arabic prose fallback: **`Cascadia Code Arabic`** (`wght 200–700`, metric-aligned `size-adjust: 98.3%`)
- **Precision Data Only (`--font-mono` + `tabular-nums`):**
  - **`Paper Mono`** (EN) + **`Cascadia Code Arabic` / `Latin`** (AR/EN) reserved strictly for DOIs, citation keys, raw BibTeX/RIS/JSON input, numeric table columns, `<Kbd>` shortcuts, and counts.

## 3. Color Palette
### Light — Crisp Alabaster + Refined Terracotta
- `--background`: `#FAF9F6` · `--surface`: `#F4F2EC` · `--surface-elevated`: `#FFFFFF`
- `--foreground`: `#1C1917` · `--muted-foreground`: `#676057` · `--border`: `#E5E0D8`
- `--primary` / `--accent-warm`: `#B84C1C` (`--accent-warm-soft`: `#F9EAE3`)
- Semantic verdicts: `--verdict-{pass,warn,fail,info,muted}` + `*-soft` and `--dup-1..6`.

### Dark — Deep Obsidian + Warm Copper
- `--background`: `#111317` · `--surface`: `#171A20` · `--surface-elevated`: `#1E222A`
- `--foreground`: `#F1F2F4` · `--muted-foreground`: `#949BA6` · `--border`: `#282C34`
- `--primary` / `--accent-warm`: `#F08B56` (`--accent-warm-soft`: `#382319`)
- Calibrated dark `--verdict-{pass,warn,fail,info,muted}` + `*-soft` and `--dup-1..6`.

## 4. Layout Architecture
- **Collapsible Studio Sidebar (`AppRail.tsx`, `224px` / `48px`):** Brand mark, workspace switcher (`Manuscript` / `Bibliography`), live **Document Outline** parsed from headings, and compact bottom utility icons (Focus Mode, Theme, EN/AR, Settings, About). Mirrors to the right edge automatically in `dir="rtl"`.
- **Quiet Unified Header (`AppHeader.tsx`, `48px`):** Segmented pill switcher (`Manuscript` | `Sources table` | `Visuals & tables`), compact `SanadStatusPill` popover, `Import`, `Ctrl+K` Command Palette trigger, and live network status.
- **Centered Paper Canvas (`LoopEditorPane.tsx`):** `max-w-3xl` rounded elevated writing sheet (`max-w-[74ch]` in `Ctrl+Shift+F` Focus Mode).
- **Full-Width Sources Table (`LoopSourcesTable.tsx`):** Filter pills (`All`, `Verified`, `Weak`, `Contradicted`), horizontal segmented audit proportion bar, `Attach PDFs`, collapsible `Summary & preflight` (`SharhLitePanel`), crisp sortable-style data grid.
- **Visuals & Tables Gallery (`LoopVisualsView.tsx`):** Responsive 2-column grid of extracted Shahid tables & figures linked to manuscript findings.
- **On-Demand Slide-Over Inspector (`OuroborosLoopWorkspace.tsx`, `380px`):** Hidden until a row, finding, or visual card is selected; closes via `×`.
- **`Ctrl+K` Command Palette (`CommandPalette.tsx`):** Fuzzy bilingual command search across tabs, sidebar toggle, actions, exports, theme, and language.

## 5. Anti-Slop Contract
- Zero hardcoded Tailwind palette classes, zero raw color literals outside `globals.css`, zero `transition-all`, zero `100vw`, logical RTL utilities everywhere (`ms-*`, `me-*`, `ps-*`, `pe-*`, `border-s-*`, `border-e-*`, `text-start`, `text-end`).
- Verified by `npm run lint:slop:strict` (`0` Floor / `0` unwaived Reflex / `0` Finish).
