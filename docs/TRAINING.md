# Training — lives in NassilaT

**All QLoRA training, corpus generation, Vast pipelines, eval harnesses, and model cards live in the [NassilaT](https://github.com/gsakkaf93/NassilaT) repository**, not in this app repo.

This repo (**Nassila**) owns the Electron app, citation engine, JSON repair guardrails, and `llama.cpp` integration hooks. When a worker facet passes eval gates in NassilaT, merge the adapter/GGUF and align prompts here (`src/engine/manuscript/grounding-llm.ts`, etc.).

**Agent entry:** [`OUROBOROS_CONTEXT.md`](./OUROBOROS_CONTEXT.md)

**Current training arc:** 7B **FT-7L (`v131`) SIGNED GO & PUBLISHED** (2026-12-18; DKL-5.6G GGUF upgrade 2026-12-24) — `nassila-sanad-7b` on `inception42/Jais-3-7B` (QLoRA, **v131** bilingual EN + AR) — **sole active Sanad tier** on Hugging Face (`BF16`, `Q8_0`, **`DKL-5.6G`** [`5.60 GiB` bilingual ΔKL-optimized recommended default & 8 GB VRAM tier, replacing uncalibrated `Q6_K`/`Q5_K_M`/`Q4_K_M`]; `Q3_K_M` excluded; plus `nassila-sanad-7b-unquant`). Legacy English-only **9B FT-6 (`v119`)** superseded; S15 (4B) and S14 (12B) retired. See NassilaT [`training/OUROBOROS_OPERATOR_MAP.md`](https://github.com/gsakkaf93/NassilaT/blob/main/training/OUROBOROS_OPERATOR_MAP.md) and [`training/EVAL_GONOGO_FT7_MEMO.md`](https://github.com/gsakkaf93/NassilaT/blob/main/training/EVAL_GONOGO_FT7_MEMO.md) §8.27–§8.30.

---

## Local layout (typical)

```
E:/Cursor Projects/
  Nassila/             ← this repo (app)
  NassilaT/            ← training pack
    training/
      OUROBOROS_OPERATOR_MAP.md
      LAPTOP_SMOKE_TEST.md
      ROADMAP.md
      scripts/
      data/
      reports/
    docs/
      DUAL_TIER_POLICY.md
```

---

## NassilaT operator index

| Need | Path (NassilaT) |
|------|-----------------|
| **Current map** | `training/OUROBOROS_OPERATOR_MAP.md` |
| Laptop smoke sign-off | `training/outputs/LAPTOP_SMOKE_SIGNOFF.md` |
| HF verify | `training/HF_RELEASE_VERIFY.md` |
| Tier 3 plan | `training/PHASE3_TIER3_GROUNDWORK.md` |
| **2.1/2.2 Arabic operator index** | `training/2.1_2.2_ARABIC_OPERATOR_INDEX.md` |
| Sidecar Vast run | `training/SIDECAR_VAST_RUNBOOK.md` |
| Product holdout build | `training/PRODUCT_HOLDOUT_BUILD.md` |
| Next Vast run | `training/PHASE2_14_12B_MULTI_CLAIM_WALKTHROUGH.md` |
| Roadmap | `training/ROADMAP.md` |
| Ship gates | `docs/DUAL_TIER_POLICY.md` |
| GO/NO-GO log | `training/EVAL_GONOGO.md` |
| Packaged OCR smoke | `docs/PACKAGED_OCR_SMOKE.md` |
| Arabic OCR adapter | `docs/ARABIC_OCR_ADAPTER.md` |
| 2.0 release (archived) | `docs/archive/RELEASE_2.0_CHECKLIST.md` |
| A/B pipeline | `training/PHASE2_9_AB_PILOT_WALKTHROUGH.md` |
| Dataset schema | `training/DATASET_SCHEMA.md` |
| Corpus | `training/CORPUS_PIPELINE.md` |
| Model cards | `training/MODEL_CARD_sanad_e4b.md`, `MODEL_CARD_sanad_12b.md` |
| Eval how-to | `training/EVALUATION_GUIDE.md` |
| Diagnosis themes | `nassila_training_diagnosis.md` |
| Archive (v1.4–v1.13) | `training/archive/` |

GitHub: [github.com/gsakkaf93/NassilaT/tree/main/training](https://github.com/gsakkaf93/NassilaT/tree/main/training)

---

## Why there is no `training/` folder here

Phase 0–1 pack was superseded by **NassilaT**. Do not duplicate; use NassilaT only.

---

## App-side integration (this repo)

| Concern | Path |
|---------|------|
| Grounding prompt + schema | `src/engine/manuscript/grounding-llm.ts` |
| JSON repair | `src/engine/manuscript/grounding-json-repair.ts` |
| Task ids + workers | `src/shared/nassila-agent-tasks.ts` |
| `llama.cpp` presets | `src/renderer/settings/llm-presets.ts` |

Prompt format aligned with engine (system/user split, SEC-05); loop UI ships per `PRODUCT.md`.
