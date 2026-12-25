# AGENTS.md — Nassila

Guidance for coding agents working on this repository. End-user documentation lives in [README.md](README.md), [docs/USER_GUIDE.md](docs/USER_GUIDE.md), and [docs/HOW_TO_GUIDE.md](docs/HOW_TO_GUIDE.md).

## Nassila workspace (3 repos)

Agents often open **one** folder. Treat these as one product surface:

| Repo | Local path | Role |
|------|------------|------|
| **Nassila** (this repo) | `E:\Cursor Projects\Nassila` | Native Tauri v2 + Rust (`maktab-core`) desktop app (engine + UI) |
| **NassilaT** | `E:\Cursor Projects\NassilaT` | Sanad training, eval, Hub publish |
| **nassila-web** | `E:\Cursor Projects\nassila-web` | Public site + docs (EN/AR) |

Cursor users may open all three via a multi-root workspace; other IDEs usually open a single repo — use the table above to reach sibling folders.

### Session start — read `codebase.txt`

Before non-trivial work, load context from **all three** Repomix snapshots (grep/search; do not read whole files unless needed):

| Repo | Snapshot |
|------|----------|
| Nassila | `Nassila/codebase.txt` |
| NassilaT | `NassilaT/codebase.txt` |
| nassila-web | `nassila-web/codebase.txt` |

- **Read-only:** never edit `codebase.txt`; change source files and regenerate the snapshot when stale.
- **Critical contract work** (schemas, Sanad JSON, IPC, release train): read **this repo's** snapshot at minimum; prefer all three.

### Cross-repo documentation sync

When the user asks to **update docs**, **announce a release**, or change **user-visible product facts** (version, codename, Sanad tier, workers, roadmap), update **every affected layer** in the same pass — not just this repo.

| Topic | Canonical (start here) | Also update |
|-------|----------------------|-------------|
| Shipped app version / changelog | `CHANGELOG.md` | `README.md`, `nassila-web/content/changelog/{en,ar}.md` ([SOP](https://github.com/gsakkaf93/nassila-web/blob/main/docs/CHANGELOG_SYNC_SOP.md)) |
| Release train / roadmap | `docs/Nassila-Ouroboros-Future.md` §5 | `STATE.md`, `docs/FEATURES-AND-TWEAKS.md`, `NassilaT/training/OUROBOROS_OPERATOR_MAP.md`, `nassila-web/lib/release-train.ts`, `nassila-web/content/docs/{en,ar}/roadmap.mdx` |
| Sanad model tier / Hub | `NassilaT/training/OUROBOROS_OPERATOR_MAP.md` | UI i18n + `llm-presets`, `docs/TRAINING.md`, nassila-web sanad/local-models docs, `NassilaT/training/hf_readmes/` |
| User-facing how-to | `docs/HOW_TO_GUIDE.md`, `docs/USER_GUIDE.md` | Matching `nassila-web/content/docs/{en,ar}/*.mdx` |
| Operator / agent brief | `docs/OUROBOROS_CONTEXT.md` | `AGENTS.md`, `NassilaT/training/AGENTS.md` |

**Rules:** EN + AR parity where both ship; strip training internals on nassila-web (eval scores, SEC-* ids); same version/codename/FT labels everywhere; if only one repo changed, list what still needs syncing in the others.

**Regenerate `codebase.txt`** (Repomix) after large structural changes. Snapshots are gitignored — do not commit them.

## Project summary

**Nassila** is a native Windows desktop app (Tauri v2 + vendored Rust `maktab-core`) for bibliography quality: import or paste references, validate offline, autocorrect common issues, verify against Crossref / PubMed / OpenAlex (L1 resolve + L2 metadata compare), flag predatory journals, deduplicate, and export via CSL/citeproc.

- **Offline by default:** editing, validation, formatting, and dedup do not require network.
- **Network on demand:** registry verification, DOI lookup, predatory-list sync, and optional LLM calls only when the user runs those actions.
- **Canonical model:** `CslItem` in [`src/engine/types.ts`](src/engine/types.ts) — keep engine logic aligned with this shape.

In-app LLM (L3 manuscript grounding, `nassila-sanad-7b` via `llama.cpp`) powers the **Manuscript** (Ouroboros loop) surface; training and eval live in **NassilaT** — see [`docs/TRAINING.md`](docs/TRAINING.md) and [`src/renderer/settings/llm-presets.ts`](src/renderer/settings/llm-presets.ts).

## Repository map

| Path | Role |
|------|------|
| [`src/engine/`](src/engine/) | Domain logic (Buckets 2–3): parser, formatter (CSL), resolver, verifier, dedup, validator, autocorrect, predatory, import, manuscript/audit, browser-safe SHA-256 |
| [`src/renderer/`](src/renderer/) | React 19 Editorial Studio UI, Zustand stores, i18n, panels, Tauri bridge (`bridge/tauri-api.ts`) |
| [`src-tauri/`](src-tauri/) | Native Rust Tauri v2 shell: SSRF-safe `reqwest` proxy, OS keyring, dialog-gated FS, menus, updates, `maktab_bridge`, `ocr_runtime` |
| [`maktab-core/`](maktab-core/) | Vendored MIT/Apache-2.0 Rust engine (`maktab-ir`, `maktab-docx`, `maktab-cite`, `maktab-pdf` + `hayro`, `maktab-ocr`, `maktab-embed`) |
| [`src/shared/`](src/shared/) | Types and constants shared across WebView2 and tests (`desktop-api.ts`, contracts) |
| [`tests/unit/`](tests/unit/) | Vitest unit tests |
| [`docs/`](docs/) | User and maintainer markdown |
| [`scripts/`](scripts/) | `sloplint.mjs`, icons, predatory bundle, skills installers |

Build output: `dist-tauri/` (Vite web bundle), `src-tauri/target/` (Rust binaries & NSIS/MSI bundles). Do not edit generated output.

## Architecture invariants

1. **Process boundaries**
   - Put citation/registry/business logic in `src/engine/` (importable from WebView2 bridge and tests).
   - External HTTP from the renderer routes through `setFetchTransport` → Rust `http_proxy_fetch` (SSRF + DNS-rebinding hardened).
   - Register new Rust commands in [`src-tauri/src/lib.rs`](src-tauri/src/lib.rs), type them in [`src/shared/desktop-api.ts`](src/shared/desktop-api.ts), and expose them in [`src/renderer/bridge/tauri-api.ts`](src/renderer/bridge/tauri-api.ts).

2. **Data**
   - Reference rows are `CslItem`; avoid parallel ad-hoc citation shapes in engine code.
   - Shared limits and flags live in `src/shared/` (e.g. [`verification-limits.ts`](src/shared/verification-limits.ts)).

3. **Formatting**
   - Bibliography output goes through citeproc ([`src/engine/formatter/citeproc-wrapper.ts`](src/engine/formatter/citeproc-wrapper.ts)) and bundled/extended styles — do not hand-build formatted reference strings in product code.

4. **Tests**
   - Engine tests use Vitest with `@engine` alias ([`vitest.config.ts`](vitest.config.ts)).
   - Default test environment is `node`; renderer tests use jsdom when needed.

## Domain rules

### Parsing (`src/engine/parser/`)

- Entry: [`parser/index.ts`](src/engine/parser/index.ts) sniffs BibTeX, RIS, CSL-JSON, plain text; heavy paths include `plain-text.ts` and `document.ts`.
- Manager imports: [`src/engine/import/`](src/engine/import/) (Zotero, Mendeley, EndNote).
- Add or change parsers with matching coverage in `tests/unit/`.

### Verification (`src/engine/verifier/`)

- Unified L1+L2 flow: [`verify-and-apply.ts`](src/engine/verifier/verify-and-apply.ts).
- **Cap:** [`MAX_VERIFICATION_ITEMS`](src/shared/verification-limits.ts) = **200** rows per run; DOI/PMID rows are prioritized first.
- Resolvers per provider under [`src/engine/resolver/`](src/engine/resolver/); HTTP via [`src/engine/network/http.ts`](src/engine/network/http.ts).

### Predatory journals (`src/engine/predatory/`)

- Bundled lists plus optional sync; IPC for updates from main process.

### Manuscript / L3 / Ouroboros (shipping)

- **Ouroboros, not Hydra** — one manuscript audit loop (upload → sources → audit → explain → export). Workers are **stages**, not seven peer destinations. Read [`docs/PRODUCT.md`](docs/PRODUCT.md) before any UI work. The current seven-item worker nav is **transitional scaffolding**, not end-state IA.
- **Shipping UI:** [`OuroborosLoopWorkspace`](src/renderer/components/loop/OuroborosLoopWorkspace.tsx) mounts when `appSurface === 'loop'` (default) in [`WorkerShell`](src/renderer/components/workers/WorkerShell.tsx). **Bibliography** mode (`appSurface === 'bibliography'`) is [`RaqimWorkspace`](src/renderer/components/workers/RaqimWorkspace.tsx).
- **Ouroboros** ([`docs/OUROBOROS.md`](docs/OUROBOROS.md), agent brief [`docs/OUROBOROS_CONTEXT.md`](docs/OUROBOROS_CONTEXT.md)): seven workers as loop stages and code modules. **Sanad** `nassila-sanad-7b` **FT-7L** (`inception42/Jais-3-7B`, `v131`, English & Arabic — SIGNED GO & published on Hugging Face, `Q6_K` recommended default / `Q5_K_M` 8 GB VRAM); legacy English-only `nassila-sanad-9b` FT-6 (`v119`) superseded; `nassila-sanad-4b` S15 / `nassila-sanad-12b` S14 retired (abstract-era) — NassilaT [`OUROBOROS_OPERATOR_MAP.md`](https://github.com/gsakkaf93/NassilaT/blob/main/training/OUROBOROS_OPERATOR_MAP.md) (app release train + FEATURES backlog in § G). Task ids: [`src/shared/nassila-agent-tasks.ts`](src/shared/nassila-agent-tasks.ts). **Training:** [`docs/TRAINING.md`](docs/TRAINING.md) → NassilaT.
- **Impeccable UI rule** — before renderer/UI changes, read [`docs/DESIGN.md`](docs/DESIGN.md) § Impeccable discipline. Reject AI-template tells: purple gradients, nested cards, Inter-only typography, identical card grids, gray-on-tinted muted text, hero metrics, decorative glass, fake progress on stubs.
- Engine code under `src/engine/manuscript/` (grounding JSON, PDF extract, segments, verify) backs the loop; security controls SEC-01–06 apply to network + LLM paths in production.
- Grounding schema and parsing: [`grounding-llm.ts`](src/engine/manuscript/grounding-llm.ts), [`grounding-json-repair.ts`](src/engine/manuscript/grounding-json-repair.ts).
- Training pack: [`docs/TRAINING.md`](docs/TRAINING.md) → [NassilaT](https://github.com/gsakkaf93/NassilaT).

## Dev environment

**Prerequisites:** Node.js 22+ (LTS recommended), Rust stable toolchain (`rustc` / `cargo`), Windows WebView2 runtime

```bash
npm install
npm run dev              # tauri dev (Vite :5174 + native Rust shell)
npm test                 # vitest run
npm run test:watch       # vitest watch
npm run typecheck        # tsc --noEmit
npm run lint             # ESLint on src/ and tests/
npm run lint:slop:strict # anti-slop UI craft gate (0 Floor / 0 Reflex / 0 Finish)
```

**Windows release builds:**

```bash
npm run build:exe        # standalone portable exe (src-tauri/target/release/nassila-desktop.exe)
npm run build            # full NSIS Setup + MSI installers (src-tauri/target/release/bundle/)
```

**Native Rust checks:**

```bash
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --quiet
```

## i18n

- **Renderer:** [`src/renderer/i18n/`](src/renderer/i18n/) — English and Arabic; RTL on `<html>` when Arabic is active.
- **Native menus:** [`src-tauri/src/menu.rs`](src-tauri/src/menu.rs).
- New user-visible strings usually need **both** renderer JSON and menu entries where applicable.
- **Arabic governance:** [docs/AR_I18N_GLOSSARY.md](docs/AR_I18N_GLOSSARY.md); agent skill [`.cursor/skills/nassila-arabic/SKILL.md`](.cursor/skills/nassila-arabic/SKILL.md); rule [`.cursor/rules/arabic-i18n.mdc`](.cursor/rules/arabic-i18n.mdc). **Ask the user before applying Arabic wording changes** — present EN, proposed AR, and rationale.
- **Key parity:** `tests/unit/i18n-key-parity.test.ts` — EN and AR `translation.json` must share the same key tree.

## Optional agent tooling

- **Generic Cursor skills:** `npm run skills:install` (downloads to `.cursor/skills/`, gitignored except project skill below).
- **Antigravity audit skills (curated):** `npm run skills:install:antigravity` — see `.cursor/skills/ANTIGRAVITY-SKILLS.md` and [SECURITY-FIX-PLAN.md](docs/SECURITY-FIX-PLAN.md).
- **Nassila engine skill:** [`.cursor/skills/nassila/SKILL.md`](.cursor/skills/nassila/SKILL.md) — use when editing parser, verifier, formatter, or resolver code.

## Change discipline

- Keep diffs **minimal** and scoped to the task; match existing naming and patterns.
- **Ouroboros product:** do not add Hydra-style peer worker tabs or ask users to copy manuscript text between modules; prefer loop-first UI per `PRODUCT.md`.
- **UI craft:** follow `DESIGN.md` Impeccable discipline; product workstation, not AI SaaS chrome.
- Run `npm test`, `npm run lint`, and `npm run typecheck` before considering work done.
- **Ouroboros engineering loop:** [`LOOP.md`](LOOP.md), [`STATE.md`](STATE.md), [`docs/MAKTAB_OCR.md`](docs/MAKTAB_OCR.md) — read at session start for pipeline/OCR work.
- **Cross-repo docs:** see § Nassila workspace — doc updates default to all three repos unless the user scopes the task.
- Add or update unit tests for engine behavior you change; **new IPC handlers** need matching validation tests under `tests/unit/` (see `docs/SECURITY-FIX-PLAN.md` preload inventory).
- Do **not** commit secrets (`.env`, API keys), large model weights, or `out/` / `dist/` artifacts.
- Do not duplicate README marketing copy here; link to user docs for product behavior.

## Product docs (users)

- [How-to guide](docs/HOW_TO_GUIDE.md)
- [User guide](docs/USER_GUIDE.md)
- [Changelog](CHANGELOG.md)
- [Ouroboros local model strategy](docs/OUROBOROS.md) (future-facing)
- [Ouroboros agent brief](docs/OUROBOROS_CONTEXT.md) — **start here for v1.5+ / worker planning**
- [Training (NassilaT)](docs/TRAINING.md) — corpus, QLoRA, Vast; not in this repo
- [Dead code inventory](docs/DEAD-CODE.md) — unmounted UI, debug leftovers, legacy IPC
- [Webpage citations roadmap (archived)](docs/archive/WEBPAGE_ROADMAP.md)
