# STT multi-model research: Cohere Transcribe 2.0 (2B) ONNX + Groq Whisper API

**Date:** 2026-12-13 · **Scope:** add a second local Cohere model (2B, for
quality/GPU desktop use) and an optional cloud fallback (Groq Whisper) to the
local-first STT plan in `docs/research-cohere-stt.md` (which covers the 450M
Nano in depth and is *not* repeated here except where the 2B differs).
**Targets:** Rust desktop (`crates/ob-stt`, `ort =2.0.0-rc.15`, features
`cuda`/`directml` already declared) + Kotlin Android (planned).

> **Method note (2B graph facts):** file sizes are from the HF API
> (`/api/models/onnx-community/cohere-transcribe-2.0-ONNX?blobs=true`), and
> tensor names/shapes/opsets were verified by downloading only the small
> `.onnx` graph headers (0.4–3.3 MB, no weights) and parsing the ONNX
> ModelProto graph inputs/outputs directly — not assumed from the Nano docs.
> Where a number is an *estimate* or from a third-party source it is labelled
> as such. No published x86-CPU ONNX RTF for the 2B was found; §1.5 gives
> bounded estimates with their derivation.

---

## 0. TL;DR

| Question | Answer |
|---|---|
| 2B onnx-community graphs: which quant to download? | **Desktop CPU: `q4`** pair (encoder 2,123,518,229 B + decoder 162,038,450 B = **2,285,556,679 B ≈ 2.29 GB**). **GPU experiment: same `q4`** (safe CPU fallback for partitioned nodes; encoder→CUDA, decoder→CPU). `q4f16` (1,616,868,132 B) only after validating its fp16 path on your ORT build. `fp32` (8,657,509,119 B) = oracle/reference only. |
| Same contract as Nano? | **Yes, at the graph boundary — verified from both repos' graph headers.** Same input/output/cache tensor *names and shapes*; the only boundary differences are decoder layer count **4 → 8** (cache tensors `0..7` instead of `0..3`) and external-data shard counts. Internal encoder width differs (768→1280, 24→48 layers) but is encapsulated: `last_hidden_state` is **[1,F,1024] in both** (projected to decoder width). Parameterise layer count + dtype from session metadata; do not hardcode 4 layers/f16. |
| 2B CPU feasibility? | Plausible on desktop x86 with `q4` (est. RTF ~0.15–0.4 on a modern 4–8-thread CPU, warm; §1.5 — *unmeasured, benchmark required*). **Not recommended as the Android default**: 2.29 GB download, ~2.7–3.5 GB peak RAM (est.), est. RTF ≳0.5 on phones. Android stays Nano; 2B is a desktop quality tier. |
| GPU via onnx-community? | Unvalidated upstream ("Node CPU only; browser WASM/WebGPU not validated"). `q4` graphs' only contrib op is `com.microsoft::MatMulNBits` (CPU MLAS loves it; classic CUDA EP tends to partition it to CPU; DirectML lacks it). For a *primary* Windows-GPU path use a plain-op export (Masterx, §1.8) behind a separate adapter — never mix graphs across bundles. |
| Groq Whisper? | Cheap, fast, OpenAI-compatible cloud fallback: `whisper-large-v3-turbo` **$0.04/audio-hour**, `whisper-large-v3` **$0.111/audio-hour**; free tier 20 RPM / 2,000 RPD / 7,200 audio-sec·h⁻¹ / 28,800 audio-sec·day⁻¹, 25 MB files. `response_format=verbose_json` + `timestamp_granularities[]=word` gives `words[]` with start/end — same shape our local engines want. **No SRT/VTT on Groq** (generate client-side if needed). |
| `gpt-4o-audio`? | Not on Groq. OpenAI's `gpt-4o-transcribe` family is a separate, ~9× pricier cloud option ($0.36/audio-hour) with a different (token/chat) surface — brief in §2.6, not recommended as the first cloud fallback. |

---

## 1. Cohere Transcribe 2.0 — the 2B model, ONNX

### 1.1 Upstream model (`CohereLabs/cohere-transcribe-2.0`)

- Open-weight, **2.15B params** (transformers table; card says "2B"),
  Apache-2.0, `conformer`-family seq2seq: **FastConformer encoder** (hidden
  1280, **48 layers**, intermediate 3840, RoPE θ=10000, QK-norm, SwiGLU,
  RMSNorm, conv kernel 9, subsampling ×8) → projector to decoder width →
  **Transformer decoder** (hidden 1024, **8 layers**, 8 query / 4 KV heads,
  head_dim 128, GQA, tied embeddings, vocab 16,384). Two encoder heads time
  the words: CTC head on layer **8** (80 ms frames, vocab 14,965) and
  word-boundary head on layer **24** (10 ms frames → `[1,T,2]`).
- Successor to `cohere-transcribe-03-2026`; Nano (450M) has identical
  features. Also a forced aligner. **No** streaming, diarization, translation,
  or custom vocabulary. Greedy decoding in all ONNX bundles.
- **14 languages** (auto-detect or explicit): `ar de el en es fr it ja ko nl
  pl pt vi zh` — Arabic, German, Greek, English, Spanish, French, Italian,
  Japanese, Korean, Dutch, Polish, Portuguese, Vietnamese, Mandarin Chinese.
  Prompt (same as Nano, verified in card/config): `[13764 ▁, 7
  <|startofcontext|>, 4 <|startoftranscript|>, 5 <|pnc|>, 221 <|verbatim|> |
  222 <|clean|>, <lang> | 21 <|unklang|>→detect]`. Language ids as in
  `research-cohere-stt.md` §1.3.
- **Word timestamps:** yes — 80 ms CTC coarse spans refined by the 10 ms
  boundary head (single encoder pass, no separate aligner). Evaluated on
  en/fr/nl only; vLLM serves the 80 ms variant, `transformers`/ONNX graphs
  carry both heads. zh/ja are timed token-by-token, others word-by-word.
- Audio: 16 kHz mono; **≤35 s per window** (`max_audio_clip_s: 35`), longer
  audio split at quiet points in the last 5 s and rejoined — identical
  frontend/chunking to Nano (§4.1 of the Nano doc applies unchanged).
- Quality (vendor-reported, card): English WER 4.39% (7 public sets) / 4.97%
  (9 sets), FLEURS-14 avg 2.99%, CHiME-6 13.26%, SwitchLingua code-switch
  7.05% (Nano: 14.91% — the 2B's clearest edge), HushBench hallucination
  0.00%. Throughput 4,310× RTF on 1×H100 **vLLM server** (3,969× with word
  timestamps) — datacenter batch numbers, *not* local latency.

### 1.2 `onnx-community/cohere-transcribe-2.0-ONNX` — exact files

Repo rev (pin this, never `main`): **`03597dd031704c6ca168d70cfe7026176dd952b5`**,
created 2026-12-08, Apache-2.0, `library_name: transformers.js`,
`usedStorage` 12,555,993,930 B (all tiers). Three dtype tiers, fp32/q4/q4f16
— **no int8/q8 in this repo**. External data is split into ~1 GiB shards;
every `.onnx_data*` sibling must sit beside its graph.

| Tier | Encoder graph + external data | Decoder merged graph + data | **Tier total** |
|---|---|---|---|
| **fp32** | `encoder_model.onnx` 1,976,392 + `_data` 1,056,752,084 + `_data_1` 1,068,236,800 + `_data_2` 1,055,129,600 + `_data_3` 1,068,236,800 + `_data_4` 1,068,236,800 + `_data_5` 1,055,129,600 + `_data_6` 1,068,236,800 + `_data_7` 543,948,800 (**8 data files**) = **7,985,883,676 B** | `decoder_model_merged.onnx` 434,403 + `.onnx_data` 671,191,040 = **671,625,443 B** | **8,657,509,119 B (8.06 GiB)** |
| **q4** | `encoder_model_q4.onnx` 2,067,265 + `_data` 1,073,694,164 + `_data_1` 1,047,756,800 (2 data files) = **2,123,518,229 B** | `decoder_model_merged_q4.onnx` 455,346 + `.onnx_data` 161,583,104 = **162,038,450 B** | **2,285,556,679 B (2.13 GiB)** |
| **q4f16** | `encoder_model_q4f16.onnx` 3,301,187 + `_data` 1,073,306,346 + `_data_1` 421,171,200 (2 data files) = **1,497,778,733 B** | `decoder_model_merged_q4f16.onnx` 600,311 + `.onnx_data` 118,489,088 = **119,089,399 B** | **1,616,868,132 B (1.51 GiB)** |

Mandatory common files (3,469,239 B total; 1,828,759 B without alignment):
`tokenizer.json` 1,816,684 · `tokenizer_config.json` 4,238 ·
`special_tokens_map.json` 4,086 · `config.json` 2,314 ·
`generation_config.json` 250 · `preprocessor_config.json` 393 ·
`processor_config.json` 1,187 · `chat_template.jinja` 1,921 ·
`alignment_tokenizer/tokenizer.json` 1,640,211 (+ config 269 — **required
for word timestamps**, see §1.7). **No mel frontend ships in this repo**
(compute log-mel yourself per Nano doc §4.1; `preprocessor_config.json` is
byte-identical to Nano's).

For comparison, Nano same-repo tiers: fp32 1,891,857,738 B · q4 543,808,495 B
· q4f16 372,679,573 B. The 2B q4 set is ~4.2× the Nano q4 download.

### 1.3 Graph contract (verified from graph headers)

Opsets: `ai.onnx 18` everywhere; q4/q4f16 add `com.microsoft 1`.
**Only contrib op in the quantised graphs is `MatMulNBits`**
(encoder 483 nodes, decoder 89 nodes in q4); attention is plain
MatMul/Softmax (no `GroupQueryAttention`/`MultiHeadAttention`). The fp32
graphs use **plain ai.onnx ops only**.

| Tensor | Contract (batch-1 use) | Notes |
|---|---|---|
| **Encoder in** `input_features` | FLOAT `[1,T,128]`, T = mel frames (10 ms hop) | No attention-mask input (single unpadded chunk; feed exactly valid frames, cf. Nano doc §4.1) |
| **Encoder out** `last_hidden_state` | FLOAT `[1,F,1024]`, F≈⌈T/8⌉ | **1024 = decoder/projector width in both sizes** (encoder-internal 1280 is encapsulated in-graph) |
| **Encoder out** `word_timestamp_logits` | FLOAT `[1,F,14965]` | Graph produces it via a **LogSoftmax** node → treat as log-probs, do **not** log-softmax again (assert ≤0 at runtime to confirm on your build) |
| **Encoder out** `word_boundary_logits` | FLOAT `[1,T,2]` | start/end logits per 10 ms frame |
| **Decoder in** `input_ids` | INT64 `[1,n]` | n = prompt length on prefill, 1 on step steps — *merged* graph handles both; **no** `attention_mask`/`position_ids`/`num_logits_to_keep` inputs in this v2 export (those belong to the v1 Optimum export, cf. voxtype) |
| **Decoder in** `encoder_hidden_states` | FLOAT (q4/fp32) or FLOAT16 (q4f16) `[1,F,1024]` | dtype follows tier — introspect, don't assume |
| **Decoder caches in** `past_key_values.{i}.decoder.{key,value}` | `[1,4,P,128]` (4 KV heads) | i = 0..**7** (2B) |
| **Decoder caches in** `past_key_values.{i}.encoder.{key,value}` | `[1,8,F,128]` (8 cross-attn heads) | computed lazily on first call (empty past), then threaded |
| **Decoder out** `logits` | FLOAT/FLOAT16 `[1,n,16384]` | argmax last row per step (greedy) |
| **Decoder out** `present.{i}.decoder/encoder.*` | same shapes, grown | thread `present.X` → `past_key_values.X` next step |

q4f16 specifics (verified): `last_hidden_state`, `word_timestamp_logits`,
`encoder_hidden_states`, all past/present KV and `logits` are **FLOAT16**;
`input_features` stays FLOAT32. `config.json` declares
`"kv_cache_dtype": {"q4f16": "float16"}` and external-data shard counts
(decoder 1, encoder fp32 8 / q4 2 / q4f16 2).

### 1.4 Same contract as Nano? — yes, with two corrections to the Nano doc

**Identical:** every tensor name above, the 1024 boundary width, 14965/16384
vocabularies, head dims (4 KV self / 8 cross, dim 128), prompt, preprocessor/
processor configs, and tokenizer files (the `preprocessor_config.json`,
`processor_config.json`, `tokenizer.json` and alignment-tokenizer blobs are
**byte-identical hashes** between the two repos). **Different:** decoder
layers 4→8 (cache indices `0..3` → `0..7`; KV memory doubles but stays
small, §1.5), encoder internals (24×768 → 48×1280; CTC head layer 8 in both,
boundary head layer 18 → **24**), tier sizes and shard counts (§1.2).

> **Corrections to `research-cohere-stt.md` §2.1** (superseded by the header
> parse above): Nano's `last_hidden_state` is `[1,F,1024]`, not `[1,F,768]`
> (the 768 is encoder-internal, pre-projector); the decoder input is
> `input_ids`, not `decoder_input_ids`. The existing `ob-stt` engine already
> uses the correct names (`engine.rs:240-241`) — good — but hardcodes
> `for l in 0..4` (Nano layer count, `engine.rs:222`), converts caches/hidden
> states to f16 unconditionally (`engine.rs:237,243` — only valid for q4f16;
> q4/fp32 decoder inputs are FLOAT32 and will type-fail), and its decoder
> loader only accepts `q4f16` files (`engine.rs:173-176`). All three must be
> generalised before 2B/q4 will run (§1.7).

### 1.5 RAM / VRAM and CPU RTF feasibility

**Weights resident** (tier totals above): q4 **2.13 GiB** · q4f16 **1.51 GiB**
· fp32 **8.06 GiB**.

**Activations (35 s window, T=3500 mel frames, F≈438):** encoder FFN/attention
transients are the peak (attention scores `[8,438,438]` fp32 ≈ 6 MB/layer,
FFN `[438,3840]` ≈ 7 MB, subsampling convs at T=3500 dominate early layers);
`word_timestamp_logits` `[438,14965]` fp32 ≈ 26 MB. Decoder KV is trivial:
cross-attn 2×`[1,8,438,128]` fp32 ≈ 3.6 MB/layer ×8 ≈ 29 MB; self-attn at
600 tokens ≈ 20 MB total. With ORT arena reuse, activations ≈ **0.2–0.5 GB**
on top of weights (estimates derived from the shapes above).

**Peak memory estimates** (labelled estimates, corroborated where noted):
q4 CPU ≈ **2.7–3.3 GB RSS** (an independent int8 ONNX export by LucaR84
measured ~2.7 GB peak on a 35 s clip under ORT CPU — different bundle,
similar weight mass); q4f16 CPU ≈ 2.0–2.6 GB (fp16 tensors may upcast in
EP kernels); fp32 ≥ 8.5 GB. **VRAM if fully GPU-placed:** q4 ≈ 2.4–2.9 GB
(weights + activations) → fits 4 GB cards only just; q4f16 ≈ 1.8–2.3 GB;
fp32 ≈ 8.4+ GB. For scale, speech.cpp's GGUF builds report 2B Q4_K memory
1.33 GiB (M5) / VRAM 1.29 GiB (RTX 2080) and Q8_0 2.33/2.29 GiB — different
runtime/quant, but the same order.

**CPU RTF:** no published ORT-CPU number for this repo exists (card:
"Validation used Node CPU" — no timing). Triangulation:

- *Scaling from Nano:* Nano q8 measured RTF 0.128 on Snapdragon 8 Gen 2
  (Casual bundle, Android). Encoder FLOPs scale ≈ (48·1280²)/(24·768²) ≈
  **5.6×**; applying that ratio → 2B Android RTF ≈ 0.6–0.8 before thermal
  effects → **batch-only on phones, expect worse**.
- *GGUF (speech.cpp, FLEURS-ja, single utterances):* 2B Q8_0 RTFx 45.7 on
  Apple M5 (p50 0.19 s), 13.2 on RTX 2080 — Apple-silicon/GPU numbers, not
  x86 ORT, quoted only to show the model is intrinsically fast when the
  whole encoder streams well.
- *Decoder cost (Masterx/WinSTT, desktop x86 CPU EP):* ~28 ms/token fp32,
  ~18 ms/token int8 → ~10–17 s of decoder time per minute of speech
  (speech ≈ 10–15 tok/s); the encoder single pass dominates the rest.

**Working estimate for planning (must benchmark, §3):** desktop x86,
4–8 intra threads, warm sessions — **q4 RTF ≈ 0.15–0.4** (2.5–6× real
time, comfortable for dictation), **fp32 RTF ≈ 0.5–1.5** (borderline/not
real-time). Cold start adds session load of 2.1 GiB of weights (memory-map
friendly; budget 1–3 s). Sessions must persist in a worker (already the
`ob-stt` design); never load per utterance.

### 1.6 GPU execution notes (CUDA / DirectML via ORT)

- Upstream validation is **CPU-only** (Node CPU; WASM/WebGPU "not
  validated"). Treat every GPU-EP claim for *this* repo as experimental
  until you log actual node placement (`SessionOptions` EP logs /
  `ort` provider dumps).
- **CUDA EP:** recent ORT (1.30+/CUDA-Plugin line) gained `MatMulNBits`
  kernels, but the classic CUDA EP historically partitions quantised/
  contrib nodes to CPU. Expect a **split placement**: standard-op encoder
  nodes on GPU, `MatMulNBits` possibly CPU. Recommended starting config:
  **encoder → CUDA, decoder → CPU** (decoder is 0.16 GB, runs per-token —
  kernel-launch overhead and small GEMVs negate GPU gain; both voxtype's
  v1 Cohere impl and Masterx pin their decoders to CPU for this reason).
  `ob-stt` currently applies one global provider list to both sessions
  (`engine.rs:72-87`) — split per-session EPs when enabling this.
- **DirectML EP:** no `MatMulNBits` acceleration → q4/q4f16 graphs partition
  heavily to CPU, and DML re-optimises the graph per new input shape
  (variable T hurts). The fp32 graphs are plain-op and DML-loadable but
  8.06 GiB of fp32 weights make them a poor GPU citizen. For a primary
  Windows-GPU path, use the plain-op export in §1.8 (separate adapter).
- **q4f16 on GPU:** fp16 activations suit tensor cores, but rotary-angle /
  RMSNorm fp16 precision risks are real (Masterx's fp16 export keeps the
  rotary subgraph fp32 for this reason). Only adopt after token-parity
  checks vs fp32 on your clips.
- ROCm/Vulkan/OpenVINO (x86): same partitioning caveats; Vulkan enters via
  the GGUF world (transcribe.cpp), not ORT. vLLM/fp16 serving stacks are
  out of scope for the desktop app.

### 1.7 Recommended download sets

Common to **all** sets (≈3.47 MB): `tokenizer.json`, `tokenizer_config.json`,
`special_tokens_map.json`, `config.json`, `generation_config.json`,
`preprocessor_config.json`, `processor_config.json`, `chat_template.jinja`,
**and `alignment_tokenizer/tokenizer.json` + its config if word timestamps
are wanted** (current `download.rs:110-114` *skips* alignment files — with
that skip, `Transcript.words` can never be filled; the download is only
1.64 MB, always take it).

| Profile | Download set | Size | Rationale |
|---|---|---|---|
| **Desktop CPU (primary)** | `encoder_model_q4.onnx` + `_data` + `_data_1`, `decoder_model_merged_q4.onnx` + `_data` + common | **≈2.29 GB** | MLAS `MatMulNBits` fp32-activation fast path on x86; safe fallback everywhere; best-understood tier |
| **Desktop CUDA (experiment)** | same q4 set; encoder session CUDA EP, decoder CPU EP | ≈2.29 GB | Partition-tolerant: falls back to CPU where needed; validate placement + RTF before advertising |
| **Desktop CUDA (small-VRAM)** | q4f16 pair + common | ≈1.62 GB | Only if fp16 path validated on your ORT/CUDA combo and token parity holds |
| **Windows DirectML GPU (primary)** | *Not this repo* — Masterx int8/fp16 plain-op tiers (§1.8) with their own adapter | enc 2,709 MB + dec 202 MB (int8, as published) | Plain-op graphs load on DML; length-masked fixed-shape input avoids re-optimisation |
| **Android** | **Stay on Nano** (q4 544 MB / q4f16 373 MB). 2B only as an explicit "quality/batch" download on ≥8 GB devices | 2.29 GB (q4) | RAM/thermal/RTF (§1.5); 35 s windows, arena off, 4 threads if attempted |
| **Reference/oracle** | fp32 pair | 8.66 GB | Token-level ground truth for quant-parity tests; never ship by default |

**`ob-stt` changes required** (from reading `engine.rs`/`download.rs`):
1. Derive decoder layer count from session outputs (`present.*.decoder.key`
   count) — replaces hardcoded `0..4`.
2. Derive cache/hidden-state element dtype from decoder session input
   metadata (voxtype pattern) — replaces unconditional f16 conversion;
   also extract logits in the tier's dtype (already handled by
   `extract_vec`, keep).
3. Decoder candidate filter must accept the *selected tier's* decoder
   (`q4`/`q4f16`/fp32), not q4f16-only; encoder/decoder tiers must match.
4. Downloader tier preference must be **per-profile** (CPU→q4, GPU→q4 then
   q4f16, Android→Nano), replacing global "q4f16-first" (`download.rs:71-79`);
   pin repo rev `03597dd0…` (2B) / `772ddbc4…` (Nano) instead of `main`, and
   verify per-file sha256 from the HF tree API before atomic commit
   (existing `.part`+rename pattern is right; add hashes).
5. Include `alignment_tokenizer/*` in the common set; implement §4.4 word
   alignment from the Nano doc before promising `words[]` (note:
   `word_timestamp_logits` here is already log-softmaxed, §1.3).

### 1.8 Other 2B ONNX exports (different contracts — do not mix)

| Repo | What it is | Why consider / caution |
|---|---|---|
| `Masterx/cohere-transcribe-2.0-ONNX` (WinSTT, Apache-2.0) | Hand-exported plain-op graphs: fp32 enc 7,968 MB/dec 604 MB; fp16 enc 3,985 MB; int8 enc 2,709 MB/dec 202 MB. Encoder returns hoisted cross-attn K/V + takes `input_lengths`; decoder takes `input_ids`,`position_ids`,`cross_bias`, no contrib ops | **The DirectML/CUDA-friendly primary-GPU option.** Different I/O (masked fixed-length inputs) → separate adapter. Verified vs PyTorch ref; int8 decoder token-identical to fp32 in 128/130 LibriSpeech clips |
| `diarizeapp/cohere-transcribe-2.0-onnx` | `encoder_model.onnx`+`.data` (7.9 GB fp32-ish), merged decoder 677 MB, W8A16 `MatMulNBits` variants claimed for CUDA/DirectML/CPU; also a QNN/NPU sibling | Marketed for hardware-aware resolution; repo license listed **CC-BY-4.0** (check obligations vs upstream Apache-2.0 before shipping) |
| `LucaR84/cohere-transcribe-2.0-onnx` | int8 dynamic graphs (enc 2,008,042,740 B, dec 152,050,276 B); ORT-CPU verified 25/28 clips token-identical to fp32 | Portable plain-op quant; another contract again |
| `kaptionai/cohere-transcribe-2.0-web`, `ryusei-46/…` | Browser/WebGPU q4 single-file exports (enc ~1.25 GB) | WebGPU-oriented; not the desktop ORT target |
| GGUF (`cstr/CrispASR`, speech.cpp, Handy/transcribe.cpp) | Q4_K 1.22 GB … Q8_0 2.29 GB files; measured RTFx in §1.5 | Already integrated in quickstt; zero-new-inference desktop fallback, second format to ship |

---

## 2. Groq Whisper API (cloud STT fallback)

### 2.1 Basics

- **Endpoint:** `POST https://api.groq.com/openai/v1/audio/transcriptions`
  (translations: `.../audio/translations`, English output, `whisper-large-v3`
  only). OpenAI-compatible.
- **Auth:** `Authorization: Bearer $GROQ_API_KEY` (+ `Content-Type` set by
  the multipart body). Keys from console.groq.com; org-level rate limits.
- **Models:** `whisper-large-v3` (multilingual, transcription **+**
  translation-to-English) and `whisper-large-v3-turbo` (multilingual,
  transcription only; pruned/fine-tuned for speed). Groq's table:
  v3 $0.111/h, speed factor 189, WER 10.3%; turbo $0.04/h, 216, WER 12%
  (vendor figures). Rule of thumb from Groq: v3 when accuracy-critical,
  turbo for best price/performance.

### 2.2 Request format (multipart/form-data)

| Field | Type | Required | Notes |
|---|---|---|---|
| `file` | file | unless `url` | audio part; types: flac, mp3, mp4, mpeg, mpga, m4a, ogg, wav, webm. First audio track only |
| `url` | string | unless `file` | URL (supports base64 data URL); the way to exceed the direct-upload size cap |
| `model` | string | **yes** | `whisper-large-v3` \| `whisper-large-v3-turbo` |
| `language` | string | no | ISO-639-1 (`en`, `tr`, …); improves accuracy/latency. Translations endpoint: `en` only |
| `response_format` | string | no (`json`) | **`json` \| `verbose_json` \| `text`** — Groq does **not** offer `srt`/`vtt`/`xml` (unlike OpenAI); build SRT client-side from segments if needed |
| `timestamp_granularities[]` | string[] | no (`segment`) | `word` and/or `segment`; **requires `response_format=verbose_json`**; `word` → `words[]`, `segment` → `segments[]` with metadata |
| `prompt` | string | no | style/spelling guidance, ≤224 tokens, same language as audio |
| `temperature` | float | no (0) | 0–1; keep 0 for STT |

Limits: file ≤ **25 MB (free) / 100 MB (developer)** direct upload (larger
via `url`, or chunk client-side); min length 0.01 s; **minimum billed length
10 s** per request. Server downsamples to 16 kHz mono; for big files
pre-convert client-side (`ffmpeg -ar 16000 -ac 1 -c:a flac`) — FLAC is
Groq's recommendation; wav is lowest-latency.

```bash
curl -X POST https://api.groq.com/openai/v1/audio/transcriptions \
  -H "Authorization: Bearer $GROQ_API_KEY" \
  -F file=@meeting.m4a \
  -F model=whisper-large-v3-turbo \
  -F language=en \
  -F response_format=verbose_json \
  -F "timestamp_granularities[]=word" \
  -F "timestamp_granularities[]=segment" \
  -F temperature=0
```

### 2.3 Response shapes

- **`json`:** `{"text": "..."}`.
- **`text`:** plain-text body (parse as a raw string, not JSON).
- **`verbose_json`:** text plus timing/metadata (fields per Groq docs;
  `words` present only when `word` granularity requested, `segments` only
  with `segment`):

```json
{
  "task": "transcribe",
  "language": "english",
  "duration": 12.34,
  "text": "Their thermal behavior is not as steady as large caves ...",
  "words": [
    {"word": " Their", "start": 0.0, "end": 0.42},
    {"word": " thermal", "start": 0.42, "end": 0.71}
  ],
  "segments": [
    {"id": 0, "seek": 0, "start": 0.0, "end": 6.24, "text": " Their thermal behavior ...",
     "tokens": [51061, 4166], "temperature": 0,
     "avg_logprob": -0.097, "compression_ratio": 1.66, "no_speech_prob": 0.013}
  ]
}
```

`avg_logprob` (≈0 = confident), `compression_ratio` (~1.0 healthy; high =
repetition hallucination risk), `no_speech_prob` (≈1 = likely non-speech)
are useful quality gates before trusting a cloud transcript. Errors return
OpenAI-style `{"error": {"message": ..., "type": ..., "code": ...}}` with
HTTP status (400 bad request/file too large, 401 bad key, 413, 429 rate
limit). 429s carry `retry-after` (seconds) plus `x-ratelimit-limit-*`,
`x-ratelimit-remaining-*`, `x-ratelimit-reset-*` headers (RPD/TPM-scoped
names even for audio; ASH/ASD enforced server-side).

### 2.4 Rate limits & pricing summary

| | Free plan | Developer plan |
|---|---|---|
| RPM / RPD (both Whisper models) | 20 / 2,000 | v3: 300 RPM · turbo: 400 RPM |
| Audio seconds | 7,200/h (ASH), 28,800/day (ASD = 8 h/day) | v3: 200K ASH · turbo: 400K ASH |
| Max file | 25 MB | 100 MB (direct; larger via `url`) |
| Price | $0 (within limits) | v3 **$0.111/audio-hour** · turbo **$0.04/audio-hour** (min billed 10 s/request) |

Cost scale: 100 h/month ≈ **$4.00 (turbo)** / $11.10 (v3); per minute
$0.00067 / $0.00185 — roughly 9–27× cheaper than OpenAI Whisper pricing
(§2.6). Limits are org-level and can change; read the account's live values
(console `/settings/limits`) rather than hardcoding, and treat the table
above as "checked 2026-12-13". Note a known interoperability trap: some
OpenAI-compatible gateways silently **drop** `timestamp_granularities[]`
when rebuilding multipart bodies (words then come back empty) — if you ever
proxy Groq, forward repeated `timestamp_granularities[]` parts verbatim.

### 2.5 Client notes (Rust + Kotlin)

**Rust (`ob-stt`):** `reqwest` with the `multipart` feature (workspace
`reqwest` currently has no multipart feature — enable it). Build
`reqwest::multipart::Form`: `part("file", Part::bytes(...).file_name(..)
.mime_str(..))` — or stream from disk to avoid loading large files;
`text("model", …)`, `text("response_format", "verbose_json")`, and
**repeat** `text("timestamp_granularities[]", "word")` /
`text("timestamp_granularities[]", "segment")` (each call appends a part —
array encoding via a single comma-joined field is *not* equivalent).
`.header("Authorization", format!("Bearer {key}"))`, `.timeout(..)`.
Parse with serde structs where `words`/`segments` are `Option<Vec<…>>`
(segment fields per §2.3); handle `text` format as a raw string branch.
Retry only on 429/5xx, honouring `retry-after`, with jittered backoff;
chunk >25 MB/free-tier files at silence boundaries with small overlaps and
stitch (Groq cookbook pattern). Key from env `GROQ_API_KEY` for dev; in-app
store in OS keychain — **never hardcode/embed a key in shipped binaries or
the APK**.

**Kotlin/Android:** OkHttp `MultipartBody.Builder().setType(FORM)`:
`addFormDataPart("file", name, file.asRequestBody(mime))` (stream the
`File`/`Uri` via a `RequestBody` — don't slurp recordings into memory),
repeated `addFormDataPart("timestamp_granularities[]", "word")`, header
`Authorization: Bearer …`. Run on `Dispatchers.IO`, cancellable coroutine;
parse JSON with kotlinx.serialization/Moshi (lenient: ignore unknown
fields); treat non-2xx by reading the error body + `retry-after` header.
Optional-file recordings should be pre-converted to 16 kHz mono FLAC/wav
(the app already resamples for local STT — reuse). Hand-rolled multipart
is deliberately recommended over an OpenAI SDK here: base-URL-pointed SDKs
differ in `timestamp_granularities[]` encoding, which is exactly the part
that silently breaks word timestamps (§2.4). Queue uploads via WorkManager
if offline tolerance is required; show provider/model + "audio leaves this
device" consent before first cloud use (local-first product promise).

### 2.6 Brief: `gpt-4o-audio` and other cloud alternatives

Groq does **not** host `gpt-4o-audio`/`gpt-4o-transcribe` — those are
OpenAI models on a different surface (audio *input tokens* via chat
completions, or OpenAI's transcription endpoint with token billing).
For orientation (secondary sources checked 2026-12-13; verify on OpenAI's
live pricing page before budgeting): `gpt-4o-transcribe` ≈ $0.006/min
($0.36/h; token alt $2.50/1M audio-in + $10/1M text-out), `gpt-4o-mini-
transcribe` ≈ $0.003/min, `whisper-1` $0.006/min, newer `gpt-transcribe`
≈ $0.0045/min. Trade-offs vs Groq Whisper: promptable/steerable and
streaming-capable variants exist at OpenAI (plus a diarizing variant), but
word timestamps/SRT availability varies by model and the response shape is
chat-shaped, not `words[]`-shaped — it would be a second adapter for ~9×
the turbo price. Recommendation: **Groq turbo/v3 as the single cloud
fallback first**; revisit OpenAI transcribe only if its diarization/
streaming becomes a product requirement. (Cohere's own hosted
`transcribe-2.0`/`-nano` API is the other aligned option — same 14
languages and word timestamps as the local models — if language parity
with the local engine matters more than price.)

---

## 3. Integration recommendation & verification checklist

**Routing (local-first):**

| Situation | Engine |
|---|---|
| Android dictation / always-on | **Nano local** (q4/q4f16), CPU EP |
| Desktop dictation (default) | **Nano local q4** (fast, 0.54 GB) |
| Desktop quality mode / batch files / code-switching-heavy audio | **2B local q4** (CPU, or CUDA-encoder/CPU-decoder if validated) |
| No GPU, poor accuracy needed fast, user-consented cloud | **Groq turbo** (verbose_json + word timestamps); v3 for hard audio |
| Offline / privacy-sensitive | local only — cloud engines must be opt-in, never auto-upload from always-on listening |

Both local engines and Groq map onto the existing `Transcript { text,
words: [(String, f64, f64)], language }`: Cohere words come from the
CTC+boundary alignment (Nano doc §4.4); Groq words map 1:1 from `words[]`.
Gate cloud results with `avg_logprob`/`no_speech_prob` if exposed in UI.

**Before shipping 2B support:**

- [ ] Benchmark `ob-stt` 2B q4 on the *worst* target desktop CPU (RTF warm/
      cold, peak RSS at 35 s windows, threads ∈ {2,4,8}); record vs Nano.
- [ ] Generalise engine per §1.7 (layer count, dtype introspection, tier
      pairing); unit-test cache threading with 8 layers (f16 and f32 tiers).
- [ ] Token-parity test q4 (and q4f16 if offered) vs fp32 on the 28 upstream
      test clips + a disfluent `clean`-mode clip; assert
      `word_timestamp_logits` ≤ 0 (log-softmax check).
- [ ] If CUDA feature is advertised: dump EP node placement for encoder and
      decoder sessions; confirm decoder pinned sensibly; measure.
- [ ] Downloader: pinned revs + sha256 manifest + resume; include alignment
      tokenizer; per-profile tier choice (§1.7).
- [ ] Groq (when added): key handling (env/keychain only), 429 `retry-after`
      parsing, >25 MB chunking, `timestamp_granularities[]` repeated-part
      encoding verified against a word-timestamp fixture, SRT generation
      from segments tested if subtitles ship.

## 4. References (accessed 2026-12-13)

- Cohere: HF `CohereLabs/cohere-transcribe-2.0` + `-nano` model cards
  (architecture, 14 languages, WER/RTFx tables, limitations);
  `onnx-community/cohere-transcribe-2.0-ONNX` (rev `03597dd0…`) and
  `…-nano-ONNX` (rev `772ddbc4…`) — HF API `?blobs=true` file inventories,
  `config.json`/`preprocessor_config.json`/`processor_config.json`, README
  ("Validation used Node CPU…"); graph headers parsed locally (opsets,
  tensor names/shapes/dtypes, `MatMulNBits` counts).
- 2B ONNX alternatives: `Masterx/cohere-transcribe-2.0-ONNX` README (tiers,
  plain-op/DirectML design, per-token CPU timings, verification);
  `diarizeapp/cohere-transcribe-2.0-onnx`; `LucaR84/cohere-transcribe-2.0-onnx`
  (int8 sizes, 2.7 GB peak); `kaptionai/cohere-transcribe-2-web`;
  speech.cpp `docs/models/cohere-transcribe.md` (GGUF memory/RTFx);
  voxtype `src/transcribe/cohere.rs` (v1 decoder contract + CPU-decoder
  rationale — v1, not v2 graphs).
- Groq: `console.groq.com/docs/speech-to-text` (endpoints, params, limits,
  response formats, segment metadata example), `…/docs/rate-limits` and
  `…/docs/models` (free/developer ASM/RPM, $0.111/$0.04 per hour, 100 MB).
- OpenAI alternatives (secondary summaries, verify live): `gpt-4o-transcribe`
  / `-mini` / `gpt-transcribe` per-minute and token pricing roundups.
- Local code read: `crates/ob-stt/{Cargo.toml,src/lib.rs,src/engine.rs,
  src/download.rs}`; prior art `docs/research-cohere-stt.md` (§2.1 items
  corrected in §1.4 above; §§4–5 frontend/downloader guidance unchanged).
