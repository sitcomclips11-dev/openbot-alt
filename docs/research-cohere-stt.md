# Cohere Transcribe 2.0 Nano 450M — fully-local STT research (Rust desktop + Kotlin Android)

**Date:** 2026-12-13 · **Scope:** local/offline speech-to-text for a Rust desktop
app (Linux/Windows x86-64) and a Kotlin Android app, using the open-weight
`CohereLabs/cohere-transcribe-2.0-nano` (Apache-2.0), preferably via ONNX.
**Target project context:** `openbot-alt` (`crates/ob-stt`, feature `onnx = ["dep:ort"]`,
`audio = ["dep:cpal"]`; Kotlin Android client planned, no Android code yet).

> **Headline finding.** There is no single "the ONNX repo". By 2026-12-13 there are
> **five incompatible ONNX contracts** for this checkpoint (onnx-community,
> whisperian/melser, rjwittams/earshot, Casual764636, sherpa-onnx), plus a GGUF
> family (handy-computer/transcribe.cpp, cstr/CrispASR) that the prior project
> `/home/ys01/quickstt` already ships on desktop. File names, tensor names and
> quantisation schemes differ per bundle — **pick one bundle, write an adapter
> for that bundle's I/O, and never mix graphs across bundles.** All of them run
> on ONNX Runtime (they need its `com.microsoft` contrib ops); none of them run
> on a generic/tract/candle-onnx style runtime without work.

---

## 0. TL;DR recommendation

| Decision | Recommendation |
|---|---|
| Desktop Rust runtime | **`ort` crate directly** (ONNX Runtime 1.31+), CPU EP, 4 intra-op threads, persistent sessions in a worker. Pin `ort = "=2.0.0-rc.15"` for new code (quickstt pins rc.12 only because `transcribe-rs` breaks after it — see §6). |
| Android Kotlin runtime | **`com.microsoft.onnxruntime:onnxruntime-android:1.32.0`** (`ai.onnxruntime.*`), CPU EP first, 4 intra-op threads, CPU memory arena **off**. NNAPI/XNNPACK are *not* helpful for `MatMulNBits` graphs (see §3.2). |
| Bundle to start with | **Phase 1 (text-only bring-up):** `melser/cohere-transcribe-2.0-nano-onnx` (raw unpacked whisperian graphs, 482 MB, precise `model_io.json`, frontend included) — simplest decoder loop to hand-write. **Phase 2 (word timestamps):** `Casual764636/cohere-transcribe-2.0-nano-onnx` q8 (626 MB, in-graph preprocessor, both timestamp heads, the only bundle *measured on Android*: RTF 0.128, 1.06 GiB peak). Run a shootout (§7) before committing; `onnx-community` q4 (544 MB) is the credible unified alternative. |
| Fastest path to *working* text (either platform) | **sherpa-onnx** — v2 support merged 2026-12-12 (PR #4481). Built-in fbank, greedy decode, Kotlin + Rust bindings. Costs: text-only (no timestamps, no `clean` mode, language must be explicit), Android must use file paths not assets. |
| Already-working alternative | **transcribe.cpp GGUF** (Handy `Q4_K_M`, 335 MB) — quickstt already integrates it on desktop with a persistent worker, quant choice and downloader. If openbot-alt can ship a worker `.so`/binary, this is zero-new-inference-code on desktop. |

---

## 1. The model (upstream)

- **Repo:** `CohereLabs/cohere-transcribe-2.0-nano`, Apache-2.0, HF-created
  2026-12-04, announced 2026-12-07. Current `main` sha at research time:
  `bb5db01cc62986c11ea68c7e141ca95a262cc35b` (note some conversions pin the
  older upstream rev `5c711e69110b7a9759876fe2e1ad4d831ab7bdc8` /
  `1ea4724e9732ff393f54a14063c70fe1641fd6a6` — weights file
  `model.safetensors` sha256 `4b59b6cec716eb988ac7e2e519293d42c5ddd6c615f58914849508f6d2bedc14`,
  912,147,414 B bf16 in both cases as far as published hashes show).
- **Docs:** HF model card, Cohere docs `docs.cohere.com/docs/transcribe`,
  transformers `cohere_asr_v2` (transformers ≥5.27.0, Python ≥3.11 for the
  PyTorch reference only).

### 1.1 Architecture (`config.json`, exact)

| Piece | Value |
|---|---|
| Architecture | `CohereAsrV2ForConditionalGeneration`, `is_encoder_decoder: true` |
| Encoder | FastConformer: hidden 768, **24 layers**, 8 heads, intermediate 2304, SiLU, RMSNorm (`eps=2.44e-10`), RoPE θ=10000, QK-norm, conv kernel 9, subsampling factor **8** (2× stride-2 convs, 256 ch, kernel 3) |
| Decoder | Transformer, hidden 1024, **4 layers**, 8 query heads / **4 KV heads (GQA)**, head_dim 128, intermediate 3072, SwiGLU, RMSNorm, RoPE (max_pos 4096), tied embeddings, vocab 16384 |
| Multimodal projector | encoder 768 → decoder 1024 (inside the encoder-side export of most bundles) |
| Alignment/timestamp heads | CTC head on encoder **layer 8** (vocab 14,965, 80 ms frames); word-boundary head on **layer 18** (hidden 256, kernel 5, dilations 1/2/4/8, 10 ms frames → `[1,T,2]` start/end logits) |
| Dtype (upstream) | bf16 (`dtype: bfloat16`) |

### 1.2 Decoder type — read this carefully

Transcription is **autoregressive encoder–decoder (seq2seq) greedy decoding**
with a KV-cached Transformer decoder. **CTC is not the transcription path** —
the CTC head (Bayes-risk CTC trained) plus the word-boundary head (BCE trained)
exist only to time words (80 ms coarse → 10 ms refined) and to force-align
existing transcripts. There is no streaming, no diarization, no translation,
no custom vocabulary (model card Limitations).

Generation defaults (`generation_config.json`): `bos=4`, `eos=3`
(`<|endoftext|>`), `pad=2`, `decoder_start_token_id=13764` (`▁`),
`max_length=512` (prompt + generated). ONNX bundles implement **greedy argmax
only** (single sequence, batch 1) — no beam search anywhere.

### 1.3 Languages (14) and prompt

Codes (processor_config + `prompt_slots`): **`ar de el en es fr it ja ko nl
pl pt vi zh`** — Arabic, German, Greek, English, Spanish, French, Italian,
Japanese, Korean, Dutch, Polish, Portuguese, Vietnamese, Chinese (Mandarin).
Auto-detect: language slot `null` → `<|unklang|>` (id 21) per
`processor_config`. Caveats: auto-detect is weaker on clips <4 s (pass the
language when known — model card); earshot deviates deliberately (omits the
language slot entirely and reads the emitted language token first, §2.3);
sherpa-onnx as merged *requires* an explicit language (§2.5).

Prompt template (6 tokens, ids verified against `tokenizer.json`):

```
[13764 ▁, 7 <|startofcontext|>, 4 <|startoftranscript|>, 5 <|pnc|>,
 221 <|verbatim|> | 222 <|clean|>, <lang> | 21 <|unklang|>]
```

Language token ids: ar 28 · de 76 · el 77 · en 62 · es 169 · fr 69 · it 97 ·
ja 98 · ko 110 · nl 60 · pl 148 · pt 149 · vi 194 · zh 50.

Modes: `verbatim` (default, keeps fillers/repetitions) and `clean`
(dictation-friendly). Token budget: cap generation at
`min(512, max(32, mel_frames/100*12))` (sherpa) and add a repetition loop-guard
(§4.3) — greedy decoding on noise can repeat a word to the cap (Casual notes
~6 tokens/s of audio is usually plenty).

### 1.4 Audio contract

16 kHz mono float PCM in [−1, 1] (upstream loader resamples files/URLs to
16 kHz and averages channels to mono — in native code *you* must resample).
Max **35 s per window** (`max_audio_clip_s: 35`, 560,000 samples); longer
audio is split at the quietest point in the last 5 s and rejoined
(`overlap_chunk_second: 5`, energy window 1600 samples = 0.1 s). Chinese and
Japanese are timed token-by-token, other languages word-by-word.

---

## 2. ONNX bundles — exact files, sizes, I/O

Sizes below are bytes from the HF tree API (`/api/models/<repo>/tree/main?
recursive=true&expand=true`, `lfs.size`; researched 2026-12-13). Repo revs
(full shas to pin, §5): onnx-community `772ddbc4…0797`, rjwittams `9cc00180…1b661`,
whisperian `0f160e83…5f25b5f`, melser `8b08c532…429449`, Casual764636 `2773f8b2…0c48`.
Every `.onnx` with external weights must keep its `.onnx.data` file(s) beside
it — they are one logical model.

### 2.1 `onnx-community/cohere-transcribe-2.0-nano-ONNX` (Transformers.js)

Purpose-built for `@huggingface/transformers` (`pipeline(..., {dtype})`, dtype
must match encoder+decoder pair). Three dtype variants, **fp32 / q4 / q4f16**
— no int8/q8 in this repo:

| Variant | Encoder (graph + data) | Decoder merged (graph + data) | Graphs total |
|---|---|---|---|
| fp32 | `encoder_model.onnx` 907,157 + `encoder_model.onnx_data` 1,068,846,548 + **`encoder_model.onnx_data_1` 419,176,448** (2 data files!) | `decoder_model_merged.onnx` 221,153 + `.onnx_data` 402,706,432 | **1,891,857,738 B** |
| q4 | `encoder_model_q4.onnx` 963,817 + `.onnx_data` 423,022,036 | `decoder_model_merged_q4.onnx` 231,730 + `.onnx_data` 119,590,912 | **543,808,495 B** |
| q4f16 | `encoder_model_q4f16.onnx` 1,393,159 + `.onnx_data` 290,239,210 | `decoder_model_merged_q4f16.onnx` 306,852 + `.onnx_data` 80,740,352 | **372,679,573 B** |

Plus mandatory text files in every case: `tokenizer.json` 1,816,684,
`tokenizer_config.json` 4,238, `special_tokens_map.json` 4,086,
`alignment_tokenizer/tokenizer.json` 1,640,211 (+config 269), `config.json`,
`preprocessor_config.json`, `processor_config.json`, `generation_config.json`,
`chat_template.jinja`. **No `frontend.f32` / mel tables ship in this repo** —
mel is computed by the transformers.js feature extractor (you must supply
filters yourself, §4.1).

I/O (standard transformers.js seq2seq-with-cache convention; verify names via
session metadata at runtime — the Rust/Kotlin code must introspect, not assume):
encoder input `input_features` float32 `[1,T,128]`, single unpadded chunk
(`requires_attention_mask=false`); encoder outputs `last_hidden_state`
`[1,F,768]`, `word_timestamp_logits` `[1,F,14965]`, `word_boundary_logits`
`[1,T,2]` where `F≈ceil(T/8)`. Decoder is the merged cached decoder:
`decoder_input_ids` int64 `[1,n]`, encoder outputs, `past_key_values.*`
(self-attention, `[1,4,P,128]` per layer) → `logits` `[1,n,16384]` + present
caches. README caveats: "Validation used Node CPU; browser WASM and WebGPU
have not been validated", alignment normalisation can differ from Python for
polytonic Greek.

**CPU note:** q4f16 (fp16 activations) targets WebGPU `shader-f16`; on CPU EP
it is legal ORT but fp16 `MatMulNBits` level-2 kernels are usually not the
fast path on x86 — prefer **q4** for native CPU work.

### 2.2 `whisperian/cohere-transcribe-2.0-nano-onnx` → `melser/…` (unpacked)

One lineage, two packagings. whisperian ships weights `byte-shuffle-gzip`
compressed as `*.onnx.data.bsgz` (**not loadable until `unpack.py` runs**);
melser republishes the identical graphs raw/unpacked with `manifest.json`,
`SHA256SUMS`, `model_io.json`, `FORMAT.md`, `validate_onnx.py` — use melser
if you choose this contract. Quantisation: encoder + cache-init 4-bit
`MatMulNBits` (symmetric, block 32, `accuracy_level=4` → ORT may quantise
activations to int8 internally); decoder is an int8 export (whisperian
`config.json` precision string `q4-encoder-int8-decoder`; melser's README
loosely says 4-bit for all three — **verify from the graph metadata before
you publish your own manifest**). Opsets: `ai.onnx 18`, `com.microsoft 1`.
Requires ORT with `com.microsoft::MatMulNBits`. Batch 1 only.

Files (melser, raw; whisperian sizes = compressed equivalents in brackets):

| File | Bytes |
|---|---|
| `encoder/model.onnx` + `.data` | 525,638 + 369,399,808 [bsgz 205,877,976] |
| `cache_init/model.onnx` + `.data` | 13,286 + 5,734,400 [bsgz 4,206,269] |
| `decoder/model.onnx` + `.data` | 81,613 + 103,862,272 [bsgz 70,880,047] |
| `frontend.f32` (400 Hann + 128×257 mel, LE f32) | 133,184 |
| `tokenizer.json` | 1,816,684 |
| **Text-only total (repo)** | **481,622,102 B** (whisperian: 284 MB compressed → 490 MB unpacked) |
| *Optional timestamps:* `encoder/model_with_timestamps.onnx` (525,031, **replaces** encoder graph) + `alignment/model.onnx` 53,866,384 (single file, weights inline) + `alignment_tokenizer/*` 1,639,886 | whisperian: 340 MB → 546 MB unpacked |

Exact I/O (`model_io.json`, verified; S = encoder frames, P = past length):

- **encoder:** in `input_features` FLOAT `[1,T,128]`, `input.attention_mask`
  BOOL `[1,T]` → out `last_hidden_state` FLOAT `[1,S,768]`,
  `output.attention_mask` INT32 `[1,S]`. With timestamps: extra
  `timestamp_hidden` (CTC, layer 8) and `boundary_hidden` (layer 18) feeding…
- **alignment (optional 4th graph):** in `input_features` + the two hidden
  tensors → CTC/boundary logits for word timing (see `word_timestamps.py`).
- **cache_init:** in `encoder_outputs.last_hidden_state` `[1,S,768]`,
  `encoder_outputs.attention_mask` INT32 `[1,S]` → out per layer i∈0..3
  `cache.cross_attention_cache.layers.{i}.keys/values` FLOAT `[1,8,S,128]`.
- **decoder:** in `decoder_input_ids` INT64 `[1,1]` (single-token steps;
  prompt fed token-by-token), `encoder_outputs.attention_mask` INT32,
  `input.cache.self_attention_cache.layers.{i}.key/value` `[1,4,P,128]`
  (P starts 0), `input.cache.cross_attention_cache.layers.{i}.key/value`
  `[1,8,S,128]` → out `logits` FLOAT `[1,1,16384]`,
  `output.cache.self_attention_cache.layers.{i}.key/value` `[1,4,P+1,128]`.

Reference loop: whisperian `transcribe.py` (`features()`, `decode_single_token()`,
`chunks()`) — port this function-for-function; it is the clearest spec for
this contract. Session settings there: `intra_op=threads (default 4)`,
`inter=1`, `ORT_ENABLE_ALL` graph optimisation for Nano, CPU mem arena only
on the decoder session, CPU EP only.

### 2.3 `rjwittams/cohere-transcribe-2-nano-onnx-q4` (Earshot, browser-first)

Exported for Earshot (ONNX Runtime Web, WebGPU→WASM), quantised 4-bit
`MatMulNBits` (encoder asymmetric block 32; decoder block 64; contrib ops
`GroupQueryAttention`/`MultiHeadAttention` — needs full ORT, not a generic
ONNX runtime). Files (repo total 579,471,136 B — no single device downloads
all of them):

| File | Bytes | Use |
|---|---|---|
| `encoder.onnx` + `.data` | 863,923 + 237,529,088 | q4 weights, **fp32 activations** |
| `encoder-fp16.onnx` + `.data` | 728,663 + 213,176,832 | q4 weights, fp16 activations (WebGPU `shader-f16`) |
| `decoder.onnx` + `.data` | 36,711 + 54,906,880 | one greedy step, ORT contrib decoder |
| `decoder.bin` + `decoder.json` | 57,731,072 + 10,956 | **custom WGSL WebGPU decoder only — unusable in Rust/Kotlin ORT** |
| `align.onnx` + `.data` | 15,483 + 14,466,240 | CTC + word-boundary heads (word timestamps) |
| `manifest.json` | 1,291 | sha256+size per file |

Reusable native-ORT subset: `encoder.onnx` pair (238,393,011 B) +
`decoder.onnx` pair (54,943,591 B) + `align.onnx` pair (14,481,723 B) =
**307,818,325 B** (the "WASM CPU speech-only" path in Earshot's own accounting;
WebGPU fp16+custom-decoder path is 286,129,246 B but needs the WGSL decoder).
**Tokenizer and mel filters are not in this repo** — they live in the Earshot
app (`assets/mel_filters.bin`, `tokenizer.json`, `ctc_tokenizer.json` in
`github.com/rjwittams/earshot`); borrow `frontend.f32` from §2.2 instead.

I/O (from `src/asr.ts`/`src/features.ts`): encoder in `features` FLOAT
`[1,T,128]` (**no attention mask** — frames are exactly `floor(N/160)` valid
frames), out `cross_k`/`cross_v` (per-layer cross-attention, heads folded:
dim0 = 4 layers, dim2 = encoder length) and optionally `h_ts`/`h_wb` when
timestamps are requested; `align.onnx` consumes those. Fused ORT decoder:
in `input_ids` INT64 `[1,n]`, `cross_k`, `cross_v`, per-layer
`past_k_{i}/past_v_{i}` `[1,4,P,128]`, `seqlens_k` INT32 `[1]`,
`total_seq_len` INT32 `[]` → `logits`, `present_k_{i}/present_v_{i}` (a traced
variant uses single `past_k/past_v` `[layers,4,P,128]`). Earshot deviations
to know: prompt omits the language slot (5 tokens) and the model's first
emitted token is the detected language; chunking 35 s/5 s; silence-skip and
repetition guards in `src/guard.ts` (ported from transcribe.cpp/cohere-metal —
worth copying).

Accuracy claim: 28 FLEURS clips, 4-bit vs fp32 output differs on ~1.5% of
words/chars, WER 17.60% vs 17.76% (noise-level, n=28). Speed (M4, WebGPU,
25 s clip): ~0.31 s total ≈83× real time — browser numbers, not transferable
to x86 CPU/Android.

**Verdict:** smallest native subset, but the most exotic contract and the
least documentation for native use. Only choose it if you also port
Earshot's TS logic faithfully.

### 2.4 `Casual764636/cohere-transcribe-2.0-nano-onnx` (q8, Android-first)

The only bundle built and measured for Android. Export: PyTorch dynamo,
opset **23**, ORT 1.32.0 quantisation — encoder `MatMulNBits` 8-bit block 32
symmetric `accuracy_level=1` (fp32 compute; accuracy_level 1 on x86, note
ORT only forces fp32-acc on AMD64), decoder 8-bit block 32 `accuracy_level=4`
(int8 compute), timestamp heads + decoder embedding stay fp32. Total
**626,039,297 B**, sha256 manifest shipped (`manifest.json` + `SHA256SUMS`):

| File | Bytes | sha256 (prefix) |
|---|---|---|
| `preprocessor.onnx` (no external data; in-graph mel frontend, dither=0) | 1,188,001 | a2bbea3c… |
| `encoder.q8f.onnx` + `.data` | 500,930 + 468,708,820 | d7db49f1… / 7ea277e4… |
| `decoder.q8.onnx` + `.data` | 61,035 + 152,096,768 | 4990bdab… / 8ed89221… |
| `tokenizer.json` | 1,816,684 | e1d0e811… |
| `alignment_tokenizer/tokenizer.json` (+config 269) | 1,639,617 | f8cc0473… |

I/O: **preprocessor** in `audio` FLOAT `[1,N]` 16 kHz mono → out
`input_features` FLOAT `[1,T,128]`, `T=N//160`. **Encoder** in
`input_features` `[1,T,128]` → out per layer `cross.{0..3}.key/value` FLOAT
`[1,8,F,128]`, `ctc_logits` `[1,F,14965]`, `boundary_logits` `[1,T,2]`,
`F=ceil(T/8)` — both timestamp heads retained at full precision (the README
stresses: without the alignment tokenizer, word times are wrong by seconds).
**Decoder** in `input_ids` INT64 `[1,n]`, `past.{0..3}.key/value`
`[1,4,P,128]`, `cross.{0..3}.key/value` → out `logits` FLOAT `[1,16384]`
(last position only, squeezed), `present.{0..3}.key/value`. Prompt
`[13764,7,4,5,mode,lang]`; greedy; stop at EOS 3; ids <255 are special and
skipped on decode (use the real special-id set instead, §4.2).

Measured (Galaxy Tab S9, Snapdragon 8 Gen 2, ORT Android 1.32.0, CPU only,
4 intra threads, **arena disabled**, one ≤35 s window at a time): RTF median
**0.128** (max 0.150) on real recordings; 10-min continuous RTF 0.110→0.127;
peak RSS **1.06 GiB** with arena off (1.3–1.5 GiB, never shrinking, with arena
on — for 5–8% speed); XNNPACK *slower* than default CPU EP; 2 threads ≈60%
slower (RTF 0.19); load 1.1 s; FLEURS-it WER 1.90% = reference, 28/28 test
clips identical tokens; word times vs reference median 0 ms / max 10 ms
(FLEURS). Warnings from the author: encoder fp32-compute variant is **slow on
x86 CPUs** (validate desktop RTF early), trim leading silence >0.3 s to last
0.2 s, cap tokens (~6/s), cut windows at pauses ≤30 s, zh/ja timing needs
token-level alignment. Word times verified in Italian only.

Big win: the in-graph preprocessor means **neither Rust nor Kotlin needs FFT/
mel code** for features (still need resampling + chunking).

### 2.5 sherpa-onnx export (k2-fsa, merged 2026-12-12, PR #4481)

`sherpa-onnx-cohere-transcribe-2.0-nano` (fp32) and `…-nano-int8`, produced by
`scripts/cohere_transcribe/v2/export_onnx.py` (opset 17, legacy TorchScript
exporter). Two single-file graphs (weights inline, no `.data`):
`cohere-encoder.onnx` / `cohere-encoder.int8.onnx`,
`cohere-decoder.onnx` / `cohere-decoder.int8.onnx`, plus generated
`tokens.txt` (from `tokenizer.json` vocab + added_tokens) and the 28 upstream
test wavs. Release tarballs: GitHub `k2-fsa/sherpa-onnx` release tag
`asr-models` (`sherpa-onnx-cohere-transcribe-2.0-nano{,-int8}.tar.bz2`);
the workflow also mirrors to `csukuangfj2/*` on HF (returned 401 at research
time — treat release tarballs as the source). **Exact byte sizes not verified
at research time — read them off the release asset before pinning.**

I/O (≥ sherpa v2.0.4-line builds containing PR #4481, merge commit
`6c0b71b6…`): encoder in `mel` FLOAT `[batch,128,T]` (**transposed vs every
other bundle** `[1,T,128]`) → out `n_layer_cross_k/v` `[4,batch,T',1024]`
(projector + cross-K norm folded in, heads folded). Decoder in `tokens`
INT64 `[batch,n]`, `in_n_layer_self_k_cache` `[4,batch,4,1024,128]` (**fixed
1024 cache length from the export dummy — allocate the full cache**),
`n_layer_cross_k/v`, `offset` INT64 `[1]` → `logits` `[batch,n,16384]`,
`out_n_layer_self_k/v_cache`. v2 detection via `model_type` metadata; GQA
head_dim read from cache shape. Int8 = dynamic QInt8, per-channel, MatMul-only,
**excluding encoder `down_proj` MatMuls** (accuracy-sensitive) — plain
`ai.onnx` quantisation, the most portable quant scheme of all bundles.

Runtime behaviour (current `offline-recognizer-cohere-transcribe-impl.h`):
fbank via kaldi-native-fbank (`feature_dim=128`, `nemo_normalize_type`=
`per_feature`, `low_freq=0`, `remove_dc_offset=false`, Hann, `is_librosa=true`);
greedy only; v2 prompt hardcoded with `<|verbatim|>` (no `clean` mode);
**language is required** (empty → error return, no `<|unklang|>` path as
merged); no timestamp/alignment heads; silent clips short-circuited on
normalised-feature max-abs ≤1.0 (their calibration: silence ≈0.09, speech >4).
Android: sherpa's Cohere impl explicitly does **not** support AssetManager —
"Please copy files to SD card" — plan on `filesDir` paths. PR testing was one
English clip (fp32+int8) plus v1 regression — treat multilingual parity as
unverified until you test it.

### 2.6 Non-ONNX context (because quickstt already uses it)

GGUF via Handy `transcribe.cpp`: repo `handy-computer/cohere-transcribe-2.0-nano-gguf`
rev `e964315c3683c5c767418452ccce0819f455ac11`; sizes/sha256: Q4_K_M
334,728,224 B `96685bb5…`, Q5_K_M 385,788,960 `b4777c48…`, Q6_K 420,820,000
`367ab6e7…`, Q8_0 527,797,280 `2afb16bc…`, BF16/F16 941,902,880. LibriSpeech
test-clean WER 1.59% (Q4_K_M…Q8_0) vs 1.60% BF16 (CUDA); Handy warns word
*timestamps* are more quant-sensitive than text (prefer Q8_0 for timing).
cstr/CrispASR GGUF goes lower (q4_k 283,641,920 B). A candle PR (#4223, open)
implements the 2B model in pure Rust from safetensors (bf16, no quantised
kernels) — watch, don't depend.

### 2.7 Lowest usable quant — bottom line

- **Absolute smallest native-ORT text path:** rjwittams subset 307.8 MB
  (q4 encoder fp32-act + q4 decoder) — but exotic I/O, no shipped tokenizer/
  mel, contrib-op decoder.
- **Smallest *documented-simple* text path:** melser/whisperian unpacked
  481.6 MB (q4 encoder + int8 decoder) with frontend + exact I/O spec.
- **With word timestamps:** onnx-community q4 543.8 MB (both heads in the
  encoder graph) or Casual q8 626 MB (heads + in-graph preprocessor, Android
  measured). q4f16 372.7 MB is smallest *with* heads but fp16 activations are
  a CPU-EP gamble.
- fp32 anything (≈1.9 GB) is reference/oracle material only.

---

## 3. Runtime choice per platform

### 3.1 Desktop Rust (Linux/Windows x86-64)

**Pick `ort` (ONNX Runtime) direct.** It is the only option that runs every
bundle above (`com.microsoft::MatMulNBits` + contrib attention ops are in
prebuilt ORT), has MLAS x86 kernels for the quantised MatMuls, and matches
the Windows/Linux threading behaviour you will also get on Android.

- **Version/pin:** new code `ort = "=2.0.0-rc.15"` (ORT 1.31, `api-31`,
  MSRV Rust 1.92; default features `download-binaries, copy-dylibs, ndarray,
  std`). quickstt pins `=2.0.0-rc.12` in `parakeet_engine` because
  `transcribe-rs 0.3.x` calls the no-arg `Session::builder()` that rc.13+
  replaced with `Session::builder(&env)` — if you reuse transcribe-rs you
  inherit that pin; if you write direct-ort code (recommended here) take
  rc.15. Note `openbot-alt`'s current `ob-stt` pin (`2.0.0-rc.10`,
  `default-features=false`, features `on-demand-api/download-binaries/
  copy-dylibs/onnxruntime`) needs updating and its feature names re-verified
  against rc.15.
- **Linking (reuse quickstt's hard-won lesson, `parakeet_engine/Cargo.toml`):**
  Windows — statically link pyke's prebuilt ORT (`download-binaries` +
  `copy-dylibs`); **do not use `load-dynamic` on Windows** (it picks up the
  inbox System32 ORT 1.17 and hangs in session creation). Linux —
  `load-dynamic` + ship/provision your own `libonnxruntime.so` and set
  `ORT_DYLIB_PATH` (quickstt provisions ORT **1.19.2** built on Ubuntu 20.04
  for glibc compatibility — that is **too old** for opset-23 Casual graphs
  and risky for newer `MatMulNBits` kernels; provision ≥1.28, ideally the
  same 1.31/1.32 line your `ort` crate targets, from a glibc-2.35-compatible
  build). `ort::init_from(path)` before any other ort call with load-dynamic.
- **Providers:** CPU EP is the baseline and the v1 target. Windows DirectML:
  quickstt uses it for Parakeet but SenseVoice's graph AVs on DML, and
  Cohere's contrib ops will partition to CPU anyway — treat GPU EPs
  (DirectML/CUDA/Vulkan-via-other-runtimes) as a later, per-bundle experiment,
  never a launch requirement. (`ort`'s Vulkan isn't an EP; Vulkan in the
  GGUF world comes from transcribe.cpp.)
- **Session options:** `intra_op = 4` default, user-tweakable 1–16 (quickstt's
  `threads_param` pattern), `inter_op = 1`, graph optimisation Level3
  (`ORT_ENABLE_ALL` — whisperian measured it best for Nano on CPU),
  `enable_cpu_mem_arena`: decoder session only / off for encoder on
  memory-tight machines. Create sessions once (encoder, [cache_init/align],
  decoder), keep them in a dedicated worker thread/actor, run one 35 s chunk
  at a time. Expected resident memory: q4-class bundle 0.3–0.6 GB weights,
  ~0.8–1.2 GB peak RSS at 35 s windows (encoder activations dominate; chunking
  caps them).

**vs candle:** pure-Rust safetensors path exists only as an open PR (#4223,
2B-focused, bf16 compute, CUDA-flash-attn showcase); CPU quantised performance
is unproven against MLAS `MatMulNBits`, and candle-onnx does not cover the
contrib ops. Revisit if/when upstream merges and benchmarks come in. Not v1.

**vs sherpa-onnx (Rust binding):** legitimate fast-forward for *text-only*
transcription — sherpa owns fbank + prompt + greedy loop. Costs: native-lib
packaging on both OSes, no timestamps/clean/auto (§2.5), cache fixed at 1024,
and you must pin a sherpa build ≥ PR #4481. Good as bring-up oracle/fallback,
weak as the final engine if the UI needs word times or clean mode.

**vs transcribe.cpp GGUF (already in quickstt):** on desktop this is honestly
the lowest-risk option *today* — worker process, JSON protocol, Vulkan/CPU,
quant choice, downloader all exist (§6). Its cost is a shipped native worker
binary per OS/arch and a second model format to support in the app. Choose it
if time-to-working beats format purity; choose direct-ort if one ONNX
contract must serve desktop+Android from one codebase.

### 3.2 Android Kotlin

**Pick ONNX Runtime Android direct** (`com.microsoft.onnxruntime:
onnxruntime-android:1.32.0`, package `ai.onnxruntime`), CPU EP.

- Gradle: `implementation("com.microsoft.onnxruntime:onnxruntime-android:1.32.0")`
  (Maven Central; older snippets show `org.onnxruntime:` — use the current
  `com.microsoft.onnxruntime` group and pin the version). One
  `OrtEnvironment`, sessions created once from **downloaded files in
  `filesDir`** (not APK assets — models are 300–626 MB; assets would bloat
  the APK and sherpa-style asset loading is unsupported for Cohere anyway).
- **Provider:** CPU first — ORT's own mobile guidance is CPU EP for quantised
  models. XNNPACK: measured *slower* than CPU on the Casual q8 bundle
  (SD8 Gen 2), `MatMulNBits` is a contrib op XNNPACK won't accelerate, and
  XNNPACK wants `intra_op=1` + spinning off (threadpool contention) — skip.
  NNAPI: unsupported contrib ops → graph partitioning/fallback CPU path
  "often less efficient than ORT" (ORT docs); skip for v1, experiment only
  behind a flag with a CPU-fallback session. QNN (Qualcomm HTP) needs
  vendor libs not in the standard AAR — out of scope for v1.
- **Threads/memory:** `setIntraOpNumThreads(4)`, `setInterOpNumThreads(1)`
  (4 was optimal on SD8 Gen 2; 2 threads = RTF 0.19 vs 0.128). **Disable the
  CPU memory arena** (`addConfigEntry("session.intra_op.enable_cpu_mem_arena",
  "0")` — verify the exact config key on 1.32): 1.06 GiB peak vs 1.3–1.5 GiB
  arena-on, for 5–8% speed. Run all inference on a single-thread executor /
  `Dispatchers.Default` with a queue of one window; never create sessions per
  utterance; close `OnnxTensor`s promptly (`use {}`).
- The `MatMulNBits` accuracy-level caveat: ORT source gates fp32-compute
  level-1 kernels to AMD64 (`kQNBitForceFp32Supported`); on ARM the same
  graph may take a slower dequant path. This is bundle-dependent (Casual
  decoder acc4/int8 is fine; its encoder acc1 measured RTF 0.128 anyway) —
  benchmark your chosen bundle on a real mid-range device, not just a Tab S9.

**vs sherpa-onnx-android (Kotlin API/AAR):** fastest Kotlin integration
(`OfflineRecognizer` with `cohere-transcribe` config, tokens.txt, built-in
fbank; ship `libonnxruntime.so`+`libsherpa-onnx-jni.so` per ABI). Same
limitations as desktop sherpa plus the no-AssetManager constraint. Reasonable
MVP/fallback; direct ORT if you need timestamps/clean.

**vs LiteRT/MediaPipe: rejected for this model.** LiteRT consumes TFLite —
there is no Cohere→TFLite converter and FastConformer+RoPE+GQA+contrib
attention would be a research port. MediaPipe Tasks bundles Whisper-class
models, not Cohere seq2seq with custom caches. Revisit only if the model
family changes.

**vs shipping a native worker binary** (quickstt's Android approach — Rust
Slint app, engines in APK `lib/arm64-v8a/`, `extractNativeLibs=true` because
`filesDir` is `noexec`): proven in quickstt for transcribe.cpp/whisper.cpp,
but for a *Kotlin* app the ORT AAR is strictly less packaging pain. Note
quickstt's Android catalog does **not** yet include Cohere (its GGUF engines
run the family, but no Android descriptor exists — §6).

---

## 4. Inference pipeline you must write (any direct-ort implementation)

### 4.1 Log-mel frontend (exact spec)

From `processor_config.json` / `preprocessor_config.json` (identical in all
repos) + whisperian `transcribe.py` + melser `FORMAT.md` + earshot
`features.ts`:

```
sample_rate = 16000 (mono float32 in [-1,1]; resample + downmix yourself)
n_fft = 512, win_length = 400, hop_length = 160 (10 ms), n_mels = 128
preemphasis = 0.97, dither = 1e-5 (reference; use 0 for inference, §below)
window: symmetric (non-periodic, torch periodic=False) Hann, length 400,
        centred in the 512 frame (offset 56)
padding: centred STFT (zero-pad outside waveform), padding_side=right
log: log(mel_energy + 2^-24)
normalisation: per-mel-bin over VALID frames only:
        (x - mean) / (sample_std(ddof=1) + 1e-5); padded frame zeroed/masked
valid_frames = floor(N / 160)         # mel frames T; need T >= 2
encoder frames F = ceil(T / 8)        # 80 ms; symbolic form ((T-1)//8)+1
```

Steps: (1) optional dither `x += 1e-5 * N(0,1)` — the reference seeds by
waveform length with MT19937-low24/Box-Muller groups of 16 for reproducibility;
**for inference use dither=0** (Casual's preprocessor and earshot both do;
feature diff ≤4.4e-4 claimed). (2) Pre-emphasis `x'[t]=x[t]−0.97·x[t−1]`,
`x'[0]=x[0]`. (3) Centre each 400-sample window at hop positions
`f·160 − 256 + 56`, zero outside `[0,N)`. (4) 512-pt FFT → power `|X|²`,
257 bins. (5) `mel = log([128×257 Slaney] · power + 2^-24)` (Slaney mel,
fmin 0, fmax 8000). (6) Per-bin normalise over the first `valid_frames` rows.
Tensor fed to encoder is float32 `[1,T,128]` (or `[batch,128,T]` for sherpa).
Whether you feed `(valid_frames)` rows or `valid_frames+1` rows **with a bool
mask** depends on the bundle (§2) — whisperian/melser want the mask form
(STFT centre-padding yields one extra frame, masked+zeroed); earshot/Casual
want exactly `floor(N/160)` rows, no mask.

Filter tables: ship `frontend.f32` (133,184 B = 400 Hann + 128·257 mel
floats LE; whisperian/melser oid `9146ac7c…`) or generate once with
librosa/torchaudio-Slaney from the processor config and freeze it in-repo
with a sha256. Optimisation (optional): mel rows are ~500/33k nonzero —
sparse-row matmul (earshot `features.ts`) is a large CPU win in Rust/Kotlin.

If you pick the Casual bundle you skip all of §4.1 (preprocessor.onnx does it
in-graph) — still write it for tests/oracle comparisons.

### 4.2 Prompt, greedy loop, tokenizer

- Build prompt ids from the table in §1.3 (hardcode the 14 language ids +
  mode ids 221/222 + auto 21; do **not** run a tokenizer just for the prompt).
- Prefill per bundle contract (multi-token call where supported, else
  token-by-token), then loop: argmax `logits` last position → next input id,
  carry self-attention caches, keep cross-attention fixed; stop at EOS 3 or
  the token cap (§1.3). Adapt cache tensor names by stripping
  `input.`/`output.`/`past.`/`present.` prefixes and matching on the
  canonical remainder (whisperian `canonical()` trick) — bundle names differ
  wildly (§2).
- Decode ids → text with the real tokenizer: Rust `tokenizers` crate on
  `tokenizer.json` (BPE, vocab 16,384, byte_fallback ✓). Kotlin has no
  first-class tokenizers binding — generate `tokens.txt` (id + piece per
  line, sherpa export-script logic), decode pieces, expand `<0xXX>` byte
  tokens to bytes→UTF-8, and skip the *special* id set from
  `added_tokens` (`special: true`, ids 0…254) rather than a `<255` heuristic.
  Strip whitespace; join chunks with `" "` (no separator for zh/ja).

### 4.3 Chunking and guards (copy these behaviours)

- Split >35 s at min-energy 0.1 s window (1600 samples) in the last 5 s
  (scan step 1600); dictation utterances are usually ≪35 s, but long-form
  files must work. (quickstt's VAD already segments 16 kHz i16; reuse its
  preroll/silence logic upstream of chunking.)
- Skip digitally-silent chunks (peak < 1e-3, earshot/cohere-metal) — Cohere
  v2 rarely hallucinates on silence (0.61% HushBench) but sherpa's impl found
  it necessary; belt and braces, it's cheap.
- Repetition guard: if generated ids end in a verbatim repeating block (or
  hit the cap), trim the tail and/or re-decode the chunk as two halves split
  at `quietMiddle` (earshot `guard.ts`, limits from transcribe.cpp:
  1-token block ×64 … 48–128-token ×4) — implement the token-level trim at
  minimum.
- Typical dictation hygiene (Casual): trim leading silence >0.3 s to the last
  0.2 s and shift word times back.

### 4.4 Word timestamps (if your bundle has the heads)

Two-stage, per `CohereAsrV2Processor.align_word_timestamps` (reference ports:
earshot `src/align.ts`, whisperian `word_timestamps.py`, candle PR `align.rs`):
(1) encode each transcript word with the **alignment tokenizer** (vocab
14,716 BPE; NFKC + casefold + punctuation-strip normaliser; drop blank `▁`
id 14964) — **never the main tokenizer** (CTC classes are alignment ids);
(2) Viterbi forced-align labels on log-softmax of `ctc_logits` `[F,14965]`
(80 ms; duplicate frames ×2 if labels don't fit) → coarse word spans;
(3) refine start/end on log-sigmoid of `boundary_logits` `[T,2]` with the
processor DP (`window=48` frames, `penalty=0.05`, `min_word=6` frames,
10 ms). zh/ja: align generated tokens, not whitespace words. Budget ~200
lines Rust/Kotlin; keep alignment errors non-fatal (fall back to CTC times,
then to no times).

---

## 5. Auto-download pattern

**URL format (HF resolve):**
`https://huggingface.co/<repo>/resolve/<revision>/<path>`
e.g. `https://huggingface.co/Casual764636/cohere-transcribe-2.0-nano-onnx/resolve/2773f8b20cc00d289a0b3ee828b65132c4102e48/encoder.q8f.onnx.data`.

- **Pin the revision = full 40-char sha, never `main`** (reproducibility +
  your hardcoded checksums stay valid). Shas in §2 header; upstream revs
  inside conversions (`5c711e69…` etc.) for provenance.
- **Checksum:** HF LFS `oid` *is* the sha256 (`GET /api/models/<repo>/tree/main?recursive=true&expand=true`
  → `lfs.oid`, `lfs.size`). At dev time, generate an in-app manifest
  `[{path, sha256, bytes}]` from that API (or reuse the bundle's own
  `manifest.json`/`SHA256SUMS` — Casual, melser, rjwittams ship theirs) and
  hardcode it. Verify sha256 of every file after download, before the atomic
  rename into place. Size floors (quickstt style, `len >= min_bytes` ⇒ skip)
  are a cheap pre-check only — they are not integrity.
- **Atomicity:** download to `<file>.part` in the model dir; only when *all*
  files of the set verify (graph + every `.data` sibling) write a commit
  marker / rename the set live. Earshot's OPFS pattern (content addressed by
  `sha256[..16]` + `<name>.ok` size marker, prune stale files) ports directly
  to a Rust/Kotlin model cache dir.
- **Transport:** reuse quickstt's ranged downloader design
  (`quickstt-core/src/models/downloader.rs`): `Range: bytes=` probe → 4–6
  parallel ranged workers for files ≥64 MB (HF CDN throttles per connection;
  ~0.3 MB/s single vs ~7 MB/s ×4 measured there), preallocated file
  (`set_len`), 4–24 MB chunks, 3 retries, throttled progress. Android:
  `HttpURLConnection`/OkHttp with `Range` resume behind a foreground-service
  notification (quickstt Android `ModelDownloader.java`: only a *complete*
  file is moved into place); offer Wi-Fi-only.
- These repos are public — no HF token needed. Still handle 429/5xx with
  backoff, and support `HF_ENDPOINT` override if you want mirror flexibility.
- Ship `LICENSE`/`NOTICE` alongside weights in the model dir (attribution
  chain; Casual/whisperian include them).

---

## 6. Reusable patterns in local `/home/ys01/quickstt` (verified by reading)

| Asset | What to reuse for openbot-alt Cohere |
|---|---|
| `quickstt-rust/quickstt-core/src/models/catalog.rs` | **Already has Cohere**: `EngineFamily::Cohere`, descriptors "Cohere Transcribe 2.0 Nano 450M (GGUF)" (`model_dir cohere/cohere-transcribe-2.0-nano`, `size_mb 335` = Q4_K_M) and 2B, `COHERE_QUANTS = [Q4_K_M, Q5_K_M, Q6_K, Q8_0]`, `cohere_gguf_name()`, `is_model_installed()` size floors, per-model params (threads/ctx/quant/backend). Language list helper includes Cohere auto-detect. |
| `…/models/downloader.rs` | `install_cohere()` → `install_tcpp_gguf()` (`handy-computer/cohere-transcribe-2.0-nano-gguf`, `resolve/main/<stem>-<quant>.gguf` — note: unpinned `main`, unlike its pinned-rev installers for Phonon-2/SenseVoice/Qwen3/LFM3 which are the pattern to copy). Plus: ranged parallel `download_file`, `install_onnxruntime_linux()` (provisions ORT 1.19.2 `.so` — upgrade before reusing for Cohere ONNX), skip-if-complete by size floor. |
| `…/models/engine.rs` | `transcribe_cohere()` via the transcribe.cpp worker (`find_cohere_gguf()` int4-first preference, threads/backend argv), `spawn_parakeet_session()` (`ORT_DYLIB_PATH` injection, stderr→logfile never null, JSON-lines stdin/stdout). |
| `parakeet_engine/src/main.rs` + `Cargo.toml` | Persistent worker protocol (`load`/`transcribe`/`transcribe_pcm` b64/`unload`/`quit`), one worker for several ONNX families, `ort =2.0.0-rc.12` pin rationale (rc.13 API break), Windows static-ORT+DirectML vs Linux `load-dynamic`+`ORT_DYLIB_PATH` split, `compact_working_set()` on unload. This is the template for an `ob-stt` worker if you want process isolation; in-process actor is the lighter alternative. |
| `quickstt-core/src/audio/pipeline.rs`, `vad.rs`, `conditioner.rs` | 16 kHz capture→segmenter (500 ms preroll, 800 ms silence, hard-silence, two-chunk start-arm anti-click rule) — feeds ≤35 s Cohere windows directly; conditioner (DC removal, soft clip) is model-agnostic. |
| `android/` (Rust/Slint, **not Kotlin**) | Engines shipped as APK `lib/arm64-v8a/*.so` (`extractNativeLibs=true`, `filesDir` is `noexec` — the four-trap list in `android/README.md` is required reading), Java `ModelDownloader` (Range-resume, complete-only move), persistent `--worker` engines, 30 s idle auto-offload (`src/store.rs` settings). **Cohere is not in the Android catalog** (Whistle bundled + 7 GGUF/whisper models): adding it = one descriptor + URL test, since `libtranscribe-cli.so` already runs the family. Useful as the native-binary fallback packaging recipe; not a Kotlin template. |
| `vosk_api/vosk-win64-0.3.42/` | Just bundled MinGW DLL trio + `libvosk.dll` (the "libvosk alone fails to load" lesson). Relevance: keep runtime dylibs next to the exe and never rely on system-installed ORT (the System32-shadowing failure in `parakeet_engine/Cargo.toml`). |

**Not transferable:** quickstt's Cohere path is GGUF/transcribe.cpp, not ONNX;
its `ort` usage is via `transcribe-rs` (Parakeet/SenseVoice transducer/CTC
graphs) and `ort-tract` for wakeword (`quickstt-rust/Cargo.toml`:
`ort =2.0.0-rc.11` + `ort-tract =0.2.0+0.22`). **tract cannot run Cohere
graphs** (no `MatMulNBits`/contrib GQA) — wakeword stays on tract, Cohere
must use real ORT.

---

## 7. Fallback plan if the ONNX graph misbehaves under `ort`

In order:

1. **Session-load failure (`MatMulNBits` / contrib op missing):** you are not
   running full ORT (tract/candle-onnx/minimal builds). Switch to a prebuilt
   ORT ≥1.28 (pyke `download-binaries`, Microsoft Android AAR, or provisioned
   `.so`). Generic-ONNX runtimes are a dead end for q4/q8 bundles — but the
   sherpa **int8 dynamic-QInt8** graphs use only standard ops and run anywhere
   (including XNNPACK/NNAPI partitions).
2. **Slow `MatMulNBits` on your target (ARM fp32-level, x86 fp16):** switch
   bundle, not runtime: Casual (acc1 x86 / acc4 Android) ⇄ onnx-community q4
   ⇄ sherpa int8. Benchmark each on the *actual* worst-case device (§8).
3. **Name/shape mismatches:** introspect `session.inputs()/outputs()`
   (Rust `ort` metadata; Kotlin `OrtSession.getInputInfo()`) and adapt via
   prefix-stripping canonicalisation (§4.2). Never hardcode another bundle's
   names.
4. **Preprocessing is the fallback work-item, always:** implement §4.1
   (Rust: `rustfft` or a small radix-2 FFT; Kotlin: port earshot `features.ts`
   — it is dependency-free). Ship frozen `frontend.f32` tables. Validate
   against whisperian `transcribe.py` features on a test wav (max abs diff
   ~1e-4 with dither=0) before debugging the graphs.
5. **Decoder loop bugs:** port whisperian `transcribe.py` /
   transformers.js seq2seq generate semantics *for your bundle*; use
   sherpa-onnx-offline (fp32) as the transcript oracle.
6. **Still blocked:** (a) sherpa-onnx end-to-end (text-only) — Rust binding or
   Android AAR; (b) transcribe.cpp GGUF worker — the quickstt-proven route,
   best fallback on desktop, proven packaging pattern on Android. Either
   beats debugging an exotic graph under deadline.

---

## 8. Risks & verification checklist (do these before locking the bundle)

- [ ] **Bundle shootout on target hardware:** load each candidate (melser,
      Casual, onnx-community q4) in `ort`/Kotlin-ORT; transcribe JFK + the 28
      upstream `tests/audio/*.wav` clips in en + one non-Latin language;
      compare tokens vs sherpa-fp32 oracle; record RTF + peak RSS
      (desktop x86 **and** one mid-range Android phone, not only a flagship).
- [ ] Verify mel frontend parity (§4.1) numerically against whisperian
      `features()` output before trusting encoder outputs.
- [ ] Verify prompt variant per bundle: explicit-lang vs `<|unklang|>` vs
      earshot's omitted-slot auto-detect; and `clean` mode actually changes
      output on a disfluent clip.
- [ ] Confirm `MatMulNBits` accuracy-level behaviour on ARM Android for your
      bundle (fp32-compute gating, §3.2) via measured RTF.
- [ ] Confirm sherpa int8 release asset sizes/shas from the GitHub
      `asr-models` release (HF mirror was 401 at research time) if sherpa is
      shortlisted.
- [ ] Pin everything: repo rev + per-file sha256 manifest (§5); test the
      downloader against a truncated/corrupt file (must reject, must resume).
- [ ] Memory: arena on/off × 35 s window × threads ∈ {2,4,8} on the lowest-
      spec target device; watch for the "arena never shrinks" growth pattern.
- [ ] Long-form: 10-minute file → chunk joins, no-space languages, loop-guard
      behaviour on a noisy/quiet passage; silence-only file → empty output.
- [ ] Word timestamps (if in scope): compare against Transformers reference
      times on the 28 clips (tolerance ~10–20 ms median); test zh/ja
      token-level path separately; never encode CTC words with the main
      tokenizer.

---

## 9. References (accessed 2026-12-13)

- Upstream model card & config/processor/generation/tokenizer files:
  `huggingface.co/CohereLabs/cohere-transcribe-2.0-nano` (sha `bb5db01c…`);
  `docs.cohere.com/docs/transcribe`; Cohere blog *Transcribe 2* (2026-12-07);
  transformers docs `model_doc/cohere_asr_v2`.
- `onnx-community/cohere-transcribe-2.0-nano-ONNX` (sha `772ddbc4…`) + its
  README usage (`dtype: fp32|q4|q4f16`); transformers.js PR #1995
  (`cohere_asr_v2` modelling/processing/alignment, branch
  `model/cohere-transcribe-2`).
- `whisperian/cohere-transcribe-2.0-nano-onnx` (sha `0f160e83…`):
  README, `transcribe.py`, `word_timestamps.py`, `unpack.py`, `config.json`
  (`onnx_bundle`); `melser/cohere-transcribe-2.0-nano-onnx` (sha `8b08c532…`):
  `FORMAT.md`, `model_io.json`, `manifest.json`, `validate_onnx.py`.
- `rjwittams/earshot` (GitHub): `src/asr.ts`, `src/features.ts`,
  `src/align.ts`, `src/guard.ts`, `src/modelstore.ts`; HF
  `rjwittams/cohere-transcribe-2-nano-onnx-q4` (sha `9cc00180…`) README +
  `manifest.json`; author post robert.wittams.com/posts/earshot (2026-12-08).
- `Casual764636/cohere-transcribe-2.0-nano-onnx` (sha `2773f8b2…`): README
  (Android measurements), `manifest.json`, `SHA256SUMS`.
- sherpa-onnx PR #4481 (merged 2026-12-12, merge `6c0b71b6…`):
  `scripts/cohere_transcribe/v2/{export_onnx.py,test_onnx.py,run.sh}`,
  `.github/workflows/export-cohere-transcribe-2.0-nano.yaml`;
  `sherpa-onnx/csrc/offline-cohere-transcribe-model.{h,cc}`,
  `offline-recognizer-cohere-transcribe-impl.h`.
- GGUF: `handy-computer/cohere-transcribe-2.0-nano-gguf` (sha `e964315c…`),
  `handy-computer/transcribe.cpp` catalog/docs for cohere-v2; `cstr/
  cohere-transcribe-2.0-nano-GGUF`; candle PR #4223 (open).
- Runtimes: `ort` crate docs.rs 2.0.0-rc.15 / ort.pyke.io (linking,
  load-dynamic, features); onnxruntime.ai mobile/NNAPI/XNNPACK docs;
  Maven Central `com.microsoft.onnxruntime:onnxruntime-android:1.32.0`;
  `ai.onnxruntime.OrtSession.SessionOptions` javadoc (addNnapi/addXnnpack).
- Local: `/home/ys01/quickstt/parakeet_engine/{Cargo.toml,src/main.rs}`,
  `quickstt-rust/quickstt-core/src/models/{catalog.rs,downloader.rs,engine.rs}`,
  `quickstt-rust/quickstt-core/src/audio/pipeline.rs`, `android/README.md`,
  `android/Cargo.toml`, `vosk_api/vosk-win64-0.3.42/`;
  `openbot-alt/crates/ob-stt/Cargo.toml`, `openbot-alt/Cargo.toml`.
