# Local TTS engines for openbot-alt — Kokoro-82M vs Pocket TTS vs Supertonic

**Date:** 2026-12-13 · **Scope:** downloadable-model, selectable-voice, fully offline
text-to-speech for a Rust desktop daemon (`ort`, ONNX Runtime CPU) and a Kotlin
Android client (ONNX Runtime Android). Candidate engines: Kokoro-82M
(hexgrad / onnx-community), Kyutai Pocket TTS, Supertone Supertonic (v2, plus the
v3 successor that sherpa-onnx now packages).

> **Headline finding.** All three are real, maintained, CPU-viable ONNX stories
> in 2026 — but they differ radically in *where the work sits*. **Supertonic**
> ships an official 4-graph ONNX pipeline with no phonemizer (raw Unicode in,
> 44.1 kHz out) and official Rust/Java examples: the smallest amount of
> hand-written glue on both platforms, at the cost of OpenRAIL-M licensing, only
> 10 voices, and an upstream that was archived in July 2026. **Kokoro** has the
> cleanest license (Apache-2.0) and by far the most voices (54), and both a
> trivial direct-`ort` graph and a mature sherpa-onnx package — but the ONNX
> graph eats *phonemes*, so you must ship a G2P (Misaki/espeak-ng) on Rust and
> Android forever. **Pocket TTS** is the only true-streaming, voice-cloning
> engine (~200 ms first chunk), but Kyutai publishes no official ONNX: you use
> sherpa-onnx's int8 re-export (or a community export) and a reference WAV per
> voice, its weights are gated CC-BY-4.0 with per-voice licences (some NC), and
> Android RTF at 100M params is unproven.

---

## 0. TL;DR recommendation

| Decision | Recommendation |
|---|---|
| Day-1 engine, fewest moving parts | **Supertonic (v3 preferred, v2 acceptable)** via direct `ort` (Rust) + direct ONNX Runtime Android (Kotlin). 4 named graphs, documented tensor contract (`py/helper.py` upstream), no G2P, 31 languages (v3), fastest by an order of magnitude. Accept OpenRAIL-M + archived-upstream risk. |
| Day-1 engine, cleanest licence / most voices | **Kokoro-82M v1.0** via sherpa-onnx (int8 multi-lang tarball) on both platforms — one library, one file layout, sid-selectable 54 voices, Apache-2.0. Budget for the phonemizer story (§1.5): sherpa lexicon + piper-phonemize, or `misaki-rs` on Rust. |
| Pocket TTS | **Phase 2**, not day 1. Adopt via sherpa-onnx int8 package when (a) voice cloning from a user WAV or (b) true frame streaming becomes a product requirement. Do not plan to download the gated HF repo from inside the app (§3.6). |
| Common architecture | New crate `crates/ob-tts` mirroring `crates/ob-stt`: a `TtsEngine` trait (`sample_rate()`, `voices()`, blocking `synthesize(text, voice, speed) -> Vec<f32>` + optional chunk callback), one adapter per engine, models downloaded to `<data_dir>/models/<engine>-<version>/` with a sha256 manifest. Android mirrors the same trait in Kotlin under the same on-disk layout. |
| Runtime pins (verify at implementation time) | Rust `ort = "=2.0.0-rc.15"` (see `research-cohere-stt.md` §0), CPU EP, static or load-dynamic per that report. Android `com.microsoft.onnxruntime:onnxruntime-android:1.32.0`. sherpa-onnx Rust crate `sherpa-onnx = "2.0.3"` (static linking by default; build script fetches prebuilt libs). |
| sherpa-onnx *binary* (`sherpa-onnx-offline-tts`) | **Prototyping only.** Fine for a 10-minute smoke test of any engine; wrong shape for a daemon (process spawn + WAV file I/O per utterance, no streaming, no cancellation). Link the library (Rust crate / Kotlin AAR) instead (§2.6, §5). |

---

## 1. Comparison table

Sizes are exact HF/GitHub release asset sizes measured 2026-12-13 (HF tree API /
GitHub release API), not rounded marketing numbers. "Smallest viable download"
means model + voices you would actually ship for one language set.

| | **Kokoro-82M v1.0** | **Pocket TTS (Kyutai)** | **Supertonic 2** | **Supertonic 3** |
|---|---|---|---|---|
| Params | 82M | ~100M (also 18M / 7M / 2M English-only variants, §2.2) | ~66M | ~99M |
| Architecture | Non-autoregressive single pass: BERT (ALBERT) phoneme encoder → duration/alignment → prosody → iSTFTNet decoder. StyleTTS2-derived. | Continuous Audio LM: causal transformer FlowLM emits one 32-dim continuous latent/frame @12.5 Hz; 1-step LSD/drifting flow head + noise → next latent; Mimi-derived codec (SEANet + transformer, RVQ replaced by continuous bottleneck) decodes to audio. SentencePiece text (no phonemes). | Non-autoregressive flow-matching Text-to-Latent (TTL) + speech AE vocoder. Char/Unicode-level (no phonemes). | Same pipeline as v2, retrained; + inline expression tags. |
| Sample rate | **24,000 Hz** mono f32 | **24,000 Hz** mono f32 | **44,100 Hz** mono (see sherpa caveat, §3.3) | **44,100 Hz** mono |
| Licence (weights) | **Apache-2.0** (hexgrad + onnx-community). G2P deps are the trap: espeak-ng/ phonemizer are GPL-3.0 (§1.5). | **CC-BY-4.0, gated (`auto`)** on HF + prohibited-use notice; code MIT. Ungated sibling `kyutai/pocket-tts-without-voice-cloning` exists. Voices individually licensed, some **CC-BY-NC** (§2.4). | **OpenRAIL-M** (use-based restrictions); sample code MIT. Upstream **archived Jul 2026** → HF now also under `supertone-oss-archive/`. | OpenRAIL-M, same archive status. |
| Languages | 8 families / 9 codes: en-US (`a`), en-GB (`b`), es (`e`), fr (`f`), hi (`h`), it (`i`), ja (`j`), pt-BR (`p`), zh (`z`) | 7 official: en, fr, de, pt, it, es, nl — **one checkpoint per language** (× optional 24-layer quality variant) | 5: en, ko, es, pt, fr | **31** + `na` (language-agnostic): ar bg cs da de el en es et fi fr hi hr hu id it ja ko lt lv nl pl pt ro ru sk sl sv tr uk vi |
| Voices | **54** named (v1.0) / 103 (v1.1-zh, zh-heavy). One 256-dim style row per phoneme-count per voice. | **27 preset** embeddings per language checkpoint (same names re-embedded per checkpoint) + **zero-shot cloning from any ~5 s WAV**, no transcript needed + hundreds more WAVs in `kyutai/tts-voices`. | **10**: `F1`–`F5`, `M1`–`M5` (JSON style = `style_ttl [1,50,256]` + `style_dp [1,8,16]`) | Same 10; v3 JSONs are version-specific (not interchangeable with v2). |
| Speed control | `speed` f32 graph input, 0.5–2.0 practical (some exports int32 — check dtype!) | **None explicit.** Temperature / sampler steps only; do not promise a speed slider. | `speed` divides predicted duration (default 1.05; ~0.8–1.2 typical, sherpa examples use 1.25) + `num_steps` denoising steps (default 8) | Same + expression tags (`<laugh>`, `<breath>`, `<sigh>`, …) |
| Streaming | No (whole chunk per call; chunk long text ≤510 phonemes, 100–200 ideal) | **Yes, true frame streaming**: 1,920-sample (80 ms) chunks, ~200 ms to first audio, ~6× real-time on M4 (vendor), 2 cores | No (per-chunk synthesis; chunks are 10–50 ms of work, so sentence-chunked playback feels instant) | No (same, per chunk) |
| G2P / text frontend needed? | **Yes — the model input is phoneme token IDs.** Misaki (en), espeak-ng (e/f/h/i/p), misaki-ja/zh. sherpa: lexicon.txt or piper-phonemize. | No. SentencePiece tokenizer (in checkpoint / sherpa `vocab.json`). Built-in frontend in sherpa too. | No. Unicode codepoint → id via `unicode_indexer.json` (≤300 chars/chunk, 120 for ko/ja), wrap text as `<lang>…</lang>`. | No (same; + tag parsing in frontend). |
| Official ONNX? | No (hexgrad ships `.pth`); **onnx-community** is the de-facto standard export (transformers.js). thewh1teagle/kokoro-onnx alternative export. | **No official ONNX.** sherpa-onnx int8 re-export (98 MB tarball) + community KevinAHM export. | **Yes — official**, 4 graphs, Rust/Java/Go/Swift/C#/Flutter examples in-tree. | Yes, same 4-graph contract, "v2-compatible public ONNX assets". |
| Smallest viable download | ~**92 MB** (onnx-community `model_quantized.onnx`) + ~0.5 MB/voice; or sherpa int8 tarball **132 MB** (v1.0 multi-lang, all voices+lexicons) | sherpa int8 tarball **98 MB** + reference WAV per voice (~0.5–2 MB); upstream fp32 safetensors 219 MB/language | fp32 official ~**263 MB** total; sherpa int8 (v2-era) tarball **85 MB** | fp32 official ~**398 MB**; sherpa int8 tarball **129 MB** |
| RTF (vendor, desktop CPU) | ~0.12–0.14 (M4 Pro, via Supertonic's comparison table) | ~0.17 (≈6× RT, M4 Air, 2 cores); ~1× on Pixel 8a GPU via community LiteRT port | 0.012–0.023 (M4 Pro, 2–5 steps) — i.e. ~10× faster than Kokoro | Similar class |
| Android path | Direct ORT (`onnxruntime-android`) + own G2P, **or** sherpa Kotlin (`OfflineTts`, examples 9/10) + piper-phonemize JNI | sherpa Kotlin (reference-audio API) — direct-`ort` means hand-writing the FlowLM/Mimi cache loop. **Benchmark first.** | Direct ORT (official Java example is the template) **or** sherpa Kotlin (Example 13 in sherpa's Android TTS app) | sherpa Kotlin Example 13; direct ORT same code as v2 |

---

## 2. Kokoro-82M

### 2.1 Provenance and exact files

Upstream `hexgrad/Kokoro-82M` (Apache-2.0) ships **PyTorch only**:

| File (hexgrad) | Size | Notes |
|---|---|---|
| `kokoro-v1_0.pth` | 327,212,226 B | fp32 weights |
| `config.json` | 2,351 B | architecture + `vocab`: 178 IPA tokens, `$`=0 is pad/unk |
| `voices/<name>.pt` | 523,425 B each × 54 | torch-saved style packs, shape `[510, 256]` f32 (verified: 510·256·4 = 522,240 B payload) |

The ONNX you actually deploy comes from **`onnx-community/Kokoro-82M-v1.0-ONNX`**
(sha `1939ad2…`, Apache-2.0, transformers.js layout). Exact sizes (HF tree API):

| File | Size | Use |
|---|---|---|
| `onnx/model.onnx` | 325,532,232 B | fp32 reference |
| `onnx/model_fp16.onnx` | 163,234,740 B | fp16 storage |
| `onnx/model_q8f16.onnx` | **86,033,585 B** | smallest; f16 activations — usually a poor trade on CPU EP (casts), test before choosing for Android |
| `onnx/model_quantized.onnx` | **92,361,116 B** | dynamic uint8 — the transformers.js/WASM-proven CPU quant; good default |
| `onnx/model_uint8.onnx` | 177,464,632 B | static uint8 weights |
| `onnx/model_uint8f16.onnx` | 114,209,226 B | |
| `onnx/model_q4f16.onnx` | 154,586,422 B | |
| `onnx/model_q4.onnx` | 305,215,966 B | bnb4-style, mostly pointless size |
| `tokenizer.json` | ~3.5 KB | token-id vocab + `$` template (pad 0 both ends) |
| `tokenizer_config.json`, `config.json` | tiny | `unk/pad_token = "$"` |
| `voices/<name>.bin` | 524,288 B each × 55 | raw f32 style packs `[512, 256]` (54 v1.0 voices + legacy `af.bin`); download **only the voices you ship** |

There is also `onnx-community/Kokoro-82M-ONNX` (v0.19-era, 11 voices) — ignore it
for new work — and `onnx-community/Kokoro-82M-v1.1-zh-ONNX` (103 voices, mostly
Chinese `zf_*`/`zm_*`, base `hexgrad/Kokoro-82M-v1.1-zh`) if Chinese matters.
Note the v1.1-zh sherpa package only exposes en+zh (see §2.5).

Alternative export (single-file voices, handy for a downloader):
`thewh1teagle/kokoro-onnx` GitHub release `model-files-v1.1` —
`kokoro-v1.0.onnx` 326 MB / `.fp16.onnx` 164 MB / `.int8.onnx` 114 MB +
`voices-v1.0.bin` 28 MB (NPZ of all 54 voices), and v1.1-zh equivalents
(103 voices, `voices-v1.1-zh.bin` 53 MB). Their graphs embed `config.json`
vocab in metadata and fixed a historical **int32 `speed`** bug (fractional
speeds truncated) — if you use an older export, read the `speed` input dtype
from the session and adapt.

### 2.2 Tensor contract (onnx-community / canonical export)

```
Inputs
  input_ids : int64   [1, N]     phoneme token ids, 0 ($) padded at BOTH ends; N ≤ 512
  style     : float32 [1, 256]   voice style row — see below
  speed     : float32 [1]        1.0 = normal (⚠ some exports declare int32/int64!)
Outputs
  waveform  : float32 [S]        mono 24 kHz samples (variable length in fp32 exports)
  duration  : int64   [N]        per-token durations (present in newer exports;
                                 absent in some older quants — inspect the graph)
```

**Style/voice format — the one non-obvious bit.** A voice `.bin`/`.pt` is not one
vector; it is a stack of 510 (or 512) style vectors, and you select the row by
utterance length: `style = pack[n_phonemes]` clamped to ≤509, where
`n_phonemes` excludes the two pad tokens (onnx-community README and kokoro.js
both do exactly this). ⚠ The thewh1teagle runtime uses `pack[len(tokens)-1]`
instead — an off-by-one that exists in the wild because of differing pad
accounting. **Pick the convention of the export you ship and verify by ear**
against a reference sample; a wrong row still produces plausible-sounding but
slightly off-prosody audio, so it won't crash your way to detection.

**Chunking:** max 510 phonemes per call; upstream guidance: voices sound best
at 100–200 tokens, weak <10–20 (bundle short replies / pad with context) and
rushy >400. Split at sentence boundaries, synthesise per chunk, concatenate.

### 2.3 Voices (v1.0, 54)

Prefix = language+gender; first letter is the `lang_code` for G2P routing.

| Lang | Code | Voices |
|---|---|---|
| American English (11F, 9M) | `a` | `af_alloy af_aoede af_bella af_heart af_jessica af_kore af_nicole af_nova af_river af_sarah af_sky am_adam am_echo am_eric am_fenrir am_liam am_michael am_onyx am_puck am_santa` |
| British English (4F, 4M) | `b` | `bf_alice bf_emma bf_isabella bf_lily bm_daniel bm_fable bm_george bm_lewis` |
| Spanish (1F, 2M) | `e` | `ef_dora em_alex em_santa` |
| French (1F) | `f` | `ff_siwis` |
| Hindi (2F, 2M) | `h` | `hf_alpha hf_beta hm_omega hm_psi` |
| Italian (1F, 1M) | `i` | `if_sara im_nicola` |
| Japanese (4F, 1M) | `j` | `jf_alpha jf_gongitsune jf_nezumi jf_tebukuro jm_kumo` |
| Brazilian Portuguese (1F, 2M) | `p` | `pf_dora pm_alex pm_santa` |
| Mandarin (4F, 4M) | `z` | `zf_xiaobei zf_xiaoni zf_xiaoxiao zf_xiaoyi zm_yunjian zm_yunxi zm_yunxia zm_yunyang` |

Voice blending is supported upstream by averaging style packs (weighted) —
free expressive control if wanted. Sample rate **24,000 Hz** everywhere.

### 2.4 G2P — required, and it is the real Kokoro integration cost

The graph does **not** accept text. Per language (hexgrad `KPipeline`):

- `a`/`b` (English): **Misaki** (`misaki[en]`) — dictionary + POS-aware rules,
  spaCy-based tokenisation (`trf=False` avoids the transformer tagger) —
  with **espeak-ng fallback** for out-of-vocabulary words.
- `e f h i p`: plain `espeak-ng` phonemisation (es, fr-fr, hi, it, pt-br).
- `j`: `misaki[ja]`; `z`: `misaki[zh]` (v1.1-zh adds new Chinese voices).

Rust/Android options, in order of fidelity:

1. **sherpa-onnx lexicon** (`lexicon-us-en.txt` etc. shipped in the tarball) —
   dictionary lookup only, misses Misaki's morphophonology/heteronym handling,
   but zero new deps and identical on both platforms. sherpa ≥2.0 also accepts
   pre-phonemised input (`phoneme_codepoints` / `tokens` in GenerationConfig).
2. **`piper-phonemize` crate / sherpa's bundled phonemizer** — espeak-ng IPA
   for any language, Rust crate embeds espeak data; Android equivalent is
   sherpa's JNI `piperPhonemizeInitialize`. Quality below Misaki for English.
3. **`misaki-rs` crate** (v0.11) — self-contained Rust port of Misaki en
   (embedded lexicon/POS weights, en-us/en-gb), optional `espeak` feature.
   Best English fidelity on desktop; **no Android story** (would need JNI —
   sherpa/piper-phonemize there instead, accepting the quality delta).

⚠ **Licence flag:** espeak-ng and the `phonemizer` bindings are **GPL-3.0**.
The model is Apache-2.0; your *distribution* terms for a bundled binary that
links espeak-ng need a conscious decision (ob-tts "should" note it). The
lexicon-only sherpa path and `misaki-rs` with `default-features=false`
(on-disk lexicon, unknown words marked ❓) avoid GPL at some quality cost.

### 2.5 sherpa-onnx assets (the packaged path)

GitHub release `tts-models`, exact tarball sizes:

| Tarball | Size | Contents |
|---|---|---|
| `kokoro-int8-multi-lang-v1_0.tar.bz2` | 132,353,410 B | v1.0, 54 spk (en+zh wired up in sherpa; other voices present) |
| `kokoro-multi-lang-v1_0.tar.bz2` | 349,886,476 B | fp32 version |
| `kokoro-int8-multi-lang-v1_1.tar.bz2` | 147,052,523 B | v1.1-zh, 103 spk (2×af, 1×bf, 55×zf, 45×zm) |
| `kokoro-multi-lang-v1_1.tar.bz2` | 364,855,331 B | fp32 version |
| `kokoro-int8-en-v0_19.tar.bz2` | 103,248,205 B | obsolete 11-voice English — skip |

Unpacked layout (v1_0/v1_1): `model.onnx`, `voices.bin` (~26 MB, all styles
concatenated — sherpa's own packing, **not** per-voice `.bin`s),
`tokens.txt`, `lexicon-us-en.txt` (+ `lexicon-zh.txt`, zh rule FSTs on v1_0),
legacy `espeak-ng-data/` (ignored since sherpa v2.0 — don't ship it).
Speaker id = index into the sorted voice list (`0→af_alloy … 27→bm_lewis,
28→ef_dora …` for v1_0 — sherpa publishes the sid→name map; **hard-code from
that map, don't reconstruct it**).

### 2.6 Integration recipes

**Download URL patterns**

```
Direct (onnx-community):  https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/main/onnx/model_quantized.onnx
                          https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/main/voices/af_heart.bin
                          https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/main/tokenizer.json
sherpa (GitHub release):  https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kokoro-int8-multi-lang-v1_0.tar.bz2

→ <data>/models/kokoro-v1.0/{model_quantized.onnx, tokenizer.json, voices/af_heart.bin, …}
```

**Rust, direct `ort`** (single graph; you own G2P + chunking; `ort` 2.0-rc API):

```rust
// crate ob-tts, backend = KokoroDirect
let env = ort::init().build()?;
let mut sess = Session::builder(&env)?.with_intra_threads(4)?
    .commit_from_file(model_path)?;                 // model_quantized.onnx
let vocab: HashMap<char/*IPA*/, i64> = load_tokenizer_json("tokenizer.json")?;
let pack: Vec<f32> = read_f32_le(voice_path)?;       // [512, 256]

for chunk in split_sentences(text) {                 // ≤510 phonemes
    let phonemes = g2p_en_us(chunk)?;                // misaki-rs / sherpa lexicon / piper-phonemize
    let ids: Vec<i64> = std::iter::once(0)
        .chain(phonemes.chars().filter_map(|c| vocab.get(&c).copied()))
        .chain([0]).collect();
    let row = (ids.len() - 2).min(509);              // style row (§2.2)
    let style = &pack[row*256..(row+1)*256];
    let outs = sess.run!(ort::inputs![
        "input_ids" => TensorRef::from(ids.as_slice()).reshape([1, ids.len()])?,
        "style"     => TensorRef::from(style).reshape([1, 256])?,
        // ⚠ read sess.inputs() first: older exports want int64 speed
        "speed"     => TensorRef::from(&[speed]).reshape([1])?,
    ])?;
    pcm.extend(outs["waveform"].try_extract_tensor::<f32>()?.1.iter().copied());
} // 24_000 Hz mono f32
```

**Rust, sherpa crate** (G2P/lexicon/chunking included; static-linked by default):

```toml
sherpa-onnx = "2.0.3"   # build script downloads matching prebuilt -lib if SHERPA_ONNX_LIB_DIR unset
```

```rust
use sherpa_onnx::{OfflineTts, OfflineTtsConfig, OfflineTtsKokoroModelConfig, GenerationConfig};
let config = OfflineTtsConfig { model: OfflineTtsModelConfig {
    kokoro: OfflineTtsKokoroModelConfig {
        model: Some("kokoro-multi-lang-v1_0/model.onnx".into()),
        voices: Some("kokoro-multi-lang-v1_0/voices.bin".into()),
        tokens: Some("kokoro-multi-lang-v1_0/tokens.txt".into()),
        lexicon: Some("kokoro-multi-lang-v1_0/lexicon-us-en.txt".into()),
        ..Default::default() },
    num_threads: 2, ..Default::default() }, ..Default::default() };
let tts = OfflineTts::create(&config).unwrap();
let audio = tts.generate_with_config(text, &GenerationConfig {
    sid: SID_AF_HEART, speed: 1.0, ..Default::default() }, None::<fn(&[f32], f32) -> bool>).unwrap();
assert_eq!(audio.sample_rate(), 24_000);   // query, don't hard-code
```

**Kotlin Android, direct ORT** (`ai.onnxruntime.*`, model downloaded to
`filesDir/models/kokoro-v1.0/` — never assets for downloadable models):

```kotlin
val env = OrtEnvironment.getEnvironment()
val sess = env.createSession(modelFile.absolutePath, OrtSession.SessionOptions()
    .setIntraOpNumThreads(4).addCPU(true))
val ids = OnnxTensor.createTensor(env, LongBuffer.wrap(idsArr), longArrayOf(1, idsArr.size.toLong()))
val style = OnnxTensor.createTensor(env, FloatBuffer.wrap(styleRow), longArrayOf(1, 256))
val speed = OnnxTensor.createTensor(env, FloatBuffer.wrap(floatArrayOf(speed)), longArrayOf(1))
val out = sess.run(mapOf("input_ids" to ids, "style" to style, "speed" to speed))
val waveform: FloatArray = (out["waveform"]!!.value as Array<*>).let { /* reshape per graph */ }
out.close(); ids.close(); style.close(); speed.close()
// play via AudioTrack(AudioAttributes USAGE_MEDIA, 24_000 Hz, PCM_FLOAT, mono, MODE_STREAM)
```

**Kotlin Android, sherpa** (AAR from `sherpa-onnx-v<ver>-android.tar.bz2` →
`jniLibs/arm64-v8a/{libonnxruntime.so, libsherpa-onnx-jni.so}`, or build
`sherpaonnx-release.aar` from `android/SherpaOnnxAar`):

```kotlin
val config = OfflineTtsConfig(model = OfflineTtsModelConfig(
    kokoro = OfflineTtsKokoroModelConfig(
        model = "$modelDir/model.onnx", voices = "$modelDir/voices.bin",
        tokens = "$modelDir/tokens.txt", lexicon = lexiconPath),
    numThreads = 2, provider = "cpu"))
val tts = OfflineTts(config = config)
val audio = tts.generateWithConfig(text,
    GenerationConfig(sid = sidAfHeart, speed = 1.0f))   // GeneratedAudio(samples, 24000)
```

**Verdict for Kokoro:** sherpa library is the pragmatic path on *both*
platforms (identical files, identical sid semantics, G2P handled); direct
`ort` only if you need Misaki-exact English on desktop and accept maintaining
two phonemisation stacks. The `sherpa-onnx-offline-tts` binary is a fine
*benchmark harness* (same flags), not a daemon backend.

---

## 3. Pocket TTS (Kyutai)

### 3.1 Architecture

From Kyutai's Jan 2026 release + Continuous Audio LM paper (arXiv:2509.06926):

- **Codec:** a Mimi-derived neural codec (SEANet convolutions + small causal
  transformer each side) whose RVQ is replaced by a **continuous 32-dim
  bottleneck**. 24 kHz audio ⇄ latents at **12.5 Hz** (1,920 samples/frame).
- **Backbone ("FlowLM"):** causal transformer. Prompt = voice audio encoded
  by the codec encoder, then SentencePiece text embeddings (lookup table,
  4,000 bins). Emits one vector `z` per frame.
- **Head:** a small MLP/Lagrangian-self-distillation (LSD) sampler turns
  `z` + random noise into the next latent in **one step** (a second,
  "drifting", head exists in newer checkpoints). An EOS head stops generation.
- Voice conditioning is therefore *prefix conditioning*: a few seconds of
  reference speech, encoded once, cached as transformer KV → the "voice
  embedding" safetensors are literally that KV cache
  (`layers.{i}.keys/values`).

So: no phonemes, no lexicon, no duration model — text in, streaming latent
frames out, Mimi decoder turns frames into 24 kHz PCM as they are produced.

### 3.2 Weights (official, gated)

`kyutai/pocket-tts` on HF is **gated-auto**: downloading requires accepting
the prohibited-use notice (no non-consensual cloning/impersonation, no
deception) and supplying contact info. Licence tag: `cc-by-4.0`; code repo
`kyutai-labs/pocket-tts` is MIT. An **ungated** sibling,
`kyutai/pocket-tts-without-voice-cloning`, zeroes the codec encoder (preset
embeddings only / no cloning).

Official layout (sizes measured via HF tree API):

| File | Size | Notes |
|---|---|---|
| `languages/english/model.safetensors` | **219,029,196 B** | the 100M checkpoint + Mimi codec, fp32. Same size for fr/de/… checkpoints. |
| `languages/<lang>/tokenizer.model` + `tokenizer.json` | ~59 KB + ~245 KB | SentencePiece Unigram, per language |
| `languages/<lang>/embeddings/<voice>.safetensors` | **3.6–7.6 MB each** | precomputed voice KV caches (27 voices under `english/`; old `embeddings_v2/v3/` dirs are for older checkpoints — match embedding set to checkpoint!) |
| `languages/english_{18m,7m,2m}_2026-10/model.safetensors` | 111,728,528 / 66,482,920 / 46,713,080 B | Oct-2026 English-only tiny models. Floor is the Mimi decoder, hence 2M-param model still 47 MB. **No sherpa ONNX package exists for these (§3.5).** |

Languages: `english french german portuguese italian spanish dutch`, most with
a `_24l` 24-layer quality/slow variant; `english_drifting_26-09` swaps the
sampler head. **One checkpoint per language** — multilingual product = N
downloads, and voice embeddings are per-checkpoint (an embedding exported
for one checkpoint is not valid for another).

### 3.3 Voices and cloning

Preset names (27 files under `languages/english/embeddings/`):
`alba anna azelma bill_boerst caro_davy charles cosette daan eponine estelle
eve fantine george giovanni jane javert jean juergen lola marius mary michael
paul peter_yearsley rafael stuart_bell vera`.
Language-typical picks: `jane`/`alba` (en), `estelle` (fr), `juergen` (de),
`giovanni` (it), `lola` (es), `rafael` (pt), `daan` (nl) — but every embedding
is present in every language folder, so cross-lingual voices are possible.

**Cloning:** `--voice any.wav` needs only ~5 s of clean speech (upstream
recommends enhancement; sample noise/reverb *is* reproduced), **no transcript**.
`pocket-tts export-voice` (or `TTSModel.get_state_for_audio_prompt` +
`export_model_state`) bakes a WAV into a fast-load `.safetensors` KV cache.
`kyutai/tts-voices` hosts hundreds of source WAVs (VCTK, Expresso, EARS,
Voice-Zero, voice donations…).

⚠ **Per-voice licences differ** (see the tts-voices repo card): voice-zero and
voice-donations are CC0, VCTK/CML are CC-BY-4.0, **Expresso and EARS are
CC-BY-NC-4.0** — e.g. `cosette`/`jean` come from NC collections. A shipped
"society of agents" voice picker must carry licence metadata per voice, or
restrict itself to CC0/CC-BY voices.

**Streaming:** upstream `TTSModel.generate_audio_stream(state, text, stop=…)`
yields 1.92k-sample chunks as decoded; ~200 ms to first chunk, ~6× real-time
on M4 Air using 2 cores (vendor numbers), infinite-length text via internal
≤50-token chunking. Cancellation via a stop event between frames.

**Sample rate: 24,000 Hz.** No explicit speed control (temperature and
sampler steps only).

### 3.4 ONNX existence — community/sherpa only

Kyutai publishes **no ONNX**. Two usable re-exports:

1. **sherpa-onnx package** `sherpa-onnx-pocket-tts-int8-2026-01-26.tar.bz2`
   (**98,337,865 B**; fp32 twin `…-2026-01-26.tar.bz2` 168,148,772 B), English
   100M checkpoint split into 5 graphs:
   `lm_main.int8.onnx`, `lm_flow.int8.onnx`, `encoder.onnx`,
   `decoder.int8.onnx`, `text_conditioner.onnx` + `vocab.json`,
   `token_scores.json`, `test_wavs/`.
2. **KevinAHM/pocket-tts-onnx-export** → HF `KevinAHM/pocket-tts-onnx`:
   per-language bundles `flow_lm_main.onnx`, `flow_lm_flow.onnx`,
   `mimi_encoder.onnx`, `mimi_decoder.onnx`, `text_conditioner.onnx`,
   `bundle.json` (state manifests), `tokenizer.model`, `bos_before_voice.npy`
   (+ `_int8` variants). `flow_lm_main` (transformer + KV state in/out) /
   `flow_lm_flow` (stateless 1-step sampler) split is the right shape for
   hand-rolled runtimes.

Also exists: Kyutai's own **Rust binary** releases (port of `xn-ptts`;
`pocket-tts-*-x86_64-unknown-linux-gnu.tar.gz`, AVX2, plus `-v2` SSE4.2
variant) — same HF cache, no Python — and candle/MLX/LiteRT community ports.
None of these is "ONNX Runtime" though; for this project sherpa-onnx is the
ONNX-shaped one.

### 3.5 Feasibility on our targets

- **Desktop Rust:** sherpa crate (below) or spawn Kyutai's Rust binary as a
  subprocess worker. Direct-`ort` with the KevinAHM bundle means implementing
  the FlowLM frame loop + two KV-cache state machines + SentencePiece
  tokenisation yourself — days of work, edge cases in EOS/temperature.
- **Android:** sherpa Kotlin has a Pocket config (`OfflineTtsPocketModelConfig`
  with the 7 files above; `voiceEmbeddingCacheCapacity=50`). The 100M int8
  bundle is ~98 MB download — phone-plausible — but the autoregressive loop
  (FlowLM + 12-layer Mimi decoder transformer) at 12.5 fps on a mid-range
  ARM CPU is **unmeasured in sherpa's docs**; the only phone data point found
  is a community LiteRT/GPU port at ~1× real-time on Pixel 8a. **Benchmark on
  target hardware before committing.** The 18M/7M/2M checkpoints would be
  the obvious Android answer *if* someone exports them (sherpa package is
  100M-only today) — flag as an upstream-watch item.
- **sherpa API shape differs from sid engines:** you pass
  `GenerationConfig.reference_audio: FloatArray + reference_sample_rate`
  (a WAV you ship per voice, ≤10 s via `extra["max_reference_audio_len"]`),
  `num_steps`, `extra["temperature"]`. There is no sid. Preset voices =
  bundled reference WAVs (or pre-baked caches where sherpa supports them).

### 3.6 Integration recipe

**Download URL patterns**

```
sherpa (recommended, ungated GitHub release):
  https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/sherpa-onnx-pocket-tts-int8-2026-01-26.tar.bz2
  → <data>/models/pocket-tts-int8/{lm_main.int8.onnx, lm_flow.int8.onnx, encoder.onnx,
                                   decoder.int8.onnx, text_conditioner.onnx,
                                   vocab.json, token_scores.json, voices/<name>.wav}

official (gated! needs accepted terms + HF token — do NOT call from the app):
  https://huggingface.co/kyutai/pocket-tts/resolve/main/languages/english/model.safetensors
  https://huggingface.co/kyutai/pocket-tts/resolve/main/languages/english/embeddings/alba.safetensors
voice source WAVs (per-voice licence, §3.3):
  https://huggingface.co/kyutai/tts-voices/resolve/main/vctk/p339_023_enhanced.wav   # jane
```

⚠ **Downloader implication:** an app-side downloader pointing at the gated
HF repo will 401 for every user who hasn't accepted Kyutai's terms. Ship
weights via your own release mirror (sherpa tarball, with CC-BY-4.0
attribution + prohibited-use notice) or bundle the sherpa tarball yourself.

**Rust (sherpa crate):**

```rust
use sherpa_onnx::{OfflineTts, OfflineTtsConfig, OfflineTtsPocketModelConfig,
                  OfflineTtsModelConfig, GenerationConfig, Wave};
let dir = "sherpa-onnx-pocket-tts-int8-2026-01-26";
let config = OfflineTtsConfig { model: OfflineTtsModelConfig {
    pocket: OfflineTtsPocketModelConfig {
        lm_flow: Some(format!("{dir}/lm_flow.int8.onnx")),
        lm_main: Some(format!("{dir}/lm_main.int8.onnx")),
        encoder: Some(format!("{dir}/encoder.onnx")),
        decoder: Some(format!("{dir}/decoder.int8.onnx")),
        text_conditioner: Some(format!("{dir}/text_conditioner.onnx")),
        vocab_json: Some(format!("{dir}/vocab.json")),
        token_scores_json: Some(format!("{dir}/token_scores.json")),
        ..Default::default() },
    num_threads: 2, ..Default::default() }, ..Default::default() };
let tts = OfflineTts::create(&config).unwrap();
let reference = Wave::read("voices/jane.wav").unwrap();   // preset voice = reference WAV
let mut extra = HashMap::new(); extra.insert("temperature".into(), "0.7".into());
let gen = GenerationConfig {
    reference_audio: Some(reference.samples().to_vec()),      // ← voice selection lives here
    reference_sample_rate: reference.sample_rate(),
    num_steps: 2, extra: Some(extra), ..Default::default() };
// callback receives (samples_so_far, progress) — diff it to stream to the player
let audio = tts.generate_with_config(text, &gen, Some(|s: &[f32], p: f32| true)).unwrap();
assert_eq!(audio.sample_rate(), 24_000);
```

**Kotlin (sherpa):** identical config transfer —
`OfflineTtsPocketModelConfig(lmFlow=…, lmMain=…, encoder=…, decoder=…,
textConditioner=…, vocabJson=…, tokenScoresJson=…)` →
`OfflineTts(config).generateWithConfig(text, GenerationConfig(
referenceAudio = wavSamples, referenceSampleRate = sr, numSteps = 2,
extra = mapOf("temperature" to "0.7")))`.
⚠ Verify callback semantics on sherpa Pocket (samples-so-far vs delta) before
wiring `AudioTrack` streaming; upstream Python streaming is chunk-true, sherpa
exposes it as a progress callback.

**Direct-`ort` (KevinAHM bundle) skeleton** — only if sherpa is unacceptable:

```text
state = FlowLM.init()                                    # from bundle.json manifests
voice_frames = mimi_encoder(reference_wav_24k)           # [T_voice, 32] continuous latents
flow_lm_main.prefill(state, voice_frames, text_tokens)   # KV cache seeded
loop {                                                   # 12.5 frames/sec
    z, state = flow_lm_main.step(state)
    latent   = flow_lm_flow(z, noise ~ N(0,1), steps=1)  # LSD 1-step head
    pcm     += mimi_decoder.step(latent)                 # 1,920 samples/frame
    if eos_head(state): break
}
```

---

## 4. Supertonic (Supertone) — v2, with v3 noted

### 4.1 What it is

Non-autoregressive flow-matching TTS (Kim et al. 2025, arXiv:2503.23108):
a char/Unicode text encoder + duration predictor feed a vector-estimation
(flow) module that denoises a Gaussian latent; a conv speech auto-encoder
vocoder renders 44.1 kHz audio. No phonemes, no lexicon — the text frontend is
Unicode codepoints (NFKD-normalised, emoji/symbol-stripped, wrapped as
`<lang>text</lang>`, mapped through `unicode_indexer.json`).

- **v1** (`Supertone/supertonic`): English only, 66M.
- **v2** (`Supertone/supertonic-2`, Jan 2026): 66M, en/ko/es/pt/fr.
- **v3** (`Supertone/supertonic-3`, Apr–May 2026): ~99M, **31 languages**
  (+ `na` agnostic), fewer repeat/skip errors, **10 expression tags**
  (`<laugh> <breath> <sigh>` …) inline in text. Same public 4-graph ONNX
  contract as v2 ("v2-compatible assets") — write the adapter once, swap
  weights.

⚠ **Upstream status:** Supertone archived the project (notice 2026-07-23);
code/weights preserved under `github.com/supertone-oss-archive/supertonic`
and HF `supertone-oss-archive/supertonic-{2,3}` (pinned revs). No hosted
demos/Voice Builder (discontinued Aug 2026). For a daemon this is acceptable
(weights are static files) but there is no upstream to fix a bad export —
pin revisions and mirror files with sha256.

### 4.2 Official ONNX files and tensor contract

Upstream layout `onnx/` (fp32; exact sizes via HF tree API):

| File | v2 size | v3 size |
|---|---|---|
| `duration_predictor.onnx` | 1,521,526 B | 3,700,147 B |
| `text_encoder.onnx` | 27,431,318 B | 36,416,150 B |
| `vector_estimator.onnx` | 132,471,364 B | 256,534,781 B |
| `vocoder.onnx` | 101,405,066 B | 101,424,195 B |
| `tts.json` | 8,699 B | 8,253 B | architecture config incl. `ae.sample_rate=44100`, latent/chunk dims |
| `unicode_indexer.json` | 262,196 B | 277,676 B | codepoint → id table |
| **Total** | **~263 MB** | **~399 MB** |

Contract per graph (upstream `py/helper.py` `TextToSpeech._infer`, the
reference implementation to copy):

```
text_ids, text_mask   ← UnicodeProcessor(text, lang):
                          NFKD → strip emoji/symbols → "<lang>"+text+"</lang>"
                          ids = unicode_indexer[ord(c)]  (int64 [B,T])
                          text_mask = length mask        (float32 [B,1,T])

duration_predictor :  text_ids, style_dp [B,8,16],  text_mask      → duration [B] (seconds)
text_encoder       :  text_ids, style_ttl [B,50,256], text_mask    → text_emb [B,256,T]
vector_estimator   :  noisy_latent [B,144,L], text_emb, style_ttl,
                      latent_mask [B,1,L], text_mask,
                      current_step f32 [B], total_step f32 [B]     → latent (same shape; iterate)
vocoder            :  latent [B,144,L]                              → wav [B, L*512*6] @ 44.1 kHz
```

(latent dim 24 × chunk-compress 6 = 144 channels; base chunk 512 samples.)
Pipeline: chunk text (≤300 chars, 120 for ko/ja; sentence-aware) →
`duration / speed` → sample Gaussian latent sized by duration `
→ run `vector_estimator` `total_step` times (default 8; 1–50 usable,
2–5 for speed) → `vocoder` → trim to `duration*44100` samples → join chunks
with 0.3 s silence. Dtypes: read them from each graph at load (upstream
exports are fp32 in HF repo; sherpa int8 builds keep the same names).

**Voice representation:** `voice_styles/{F1..F5,M1..M5}.json`, ~420 KB (v2) /
~292 KB (v3) each:
`{ "style_ttl": {"data": […], "dims": [1,50,256]}, "style_dp": {"data": […], "dims": [1,8,16]}, "metadata": … }`.
That's the whole voice: two small float arrays. Mixing voices = weighted
average of the arrays (community "Voice Mixer" does exactly this) — cheap
expressive control if wanted. **No reference-audio cloning** in the open
weights (the hosted Voice Builder that produced custom JSONs is discontinued;
custom JSONs created earlier remain usable files).

**Expressive control:** `speed` (default 1.05), `total_step` (quality/speed),
`lang` ∈ {31 codes, `na`}, **v3 expression tags** inline. sherpa exposes the
same as `GenerationConfig{sid, speed, num_steps, extra["lang"]}`.

⚠ **Sample-rate discrepancy to resolve at integration:** upstream `tts.json`
says `ae.sample_rate = 44100` and the vocoder emits 44.1 kHz; sherpa's
generated per-language sample pages list "24000" for supertonic-3 (sherpa
reads the rate from `tts.json` at runtime, so its docs table is almost
certainly templating residue). **Trust `tts.sample_rate()` / `tts.json`,
never the docs table**, and assert it in a smoke test.

Community repack: `onnx-community/Supertonic-TTS-2-ONNX` merges into 3 graphs
(`text_encoder` incl. duration predictor, `latent_denoiser` =
vector_estimator, `voice_decoder` = vocoder) with external `.onnx_data` sidecars.
Prefer the **upstream 4-graph layout** for direct `ort` — it matches
Supertone's own Rust/Java examples file-for-file.

### 4.3 sherpa-onnx packaging

| Tarball | Size | Version |
|---|---|---|
| `sherpa-onnx-supertonic-tts-int8-2026-03-06.tar.bz2` | 84,692,981 B | v2-era |
| `sherpa-onnx-supertonic-3-tts-int8-2026-05-11.tar.bz2` | 128,774,318 B | **v3, current** |

Layout: `duration_predictor.int8.onnx`, `text_encoder.int8.onnx`,
`vector_estimator.int8.onnx`, `vocoder.int8.onnx`, `tts.json`,
`unicode_indexer.bin`, `voice.bin` (all 10 styles packed; `sid` 0–9 selects —
map sid→`F1…M5` from sherpa's samples page at integration time and pin it in a
test, the docs' sid table renders empty). Kotlin Android example 13 and a
Rust example (`rust-api-examples/examples/supertonic_tts.rs`) exist upstream.

### 4.4 Licence

Weights **OpenRAIL-M** (BigScience Open RAIL-M): permissive with use-based
restrictions (no disallowed content/deception uses; restrictions must flow
downstream). Sample code MIT. Ship the LICENSE text with the model dir;
ob-tts NOTICE should list it next to the Apache-2.0 (Kokoro) / CC-BY-4.0
(Pocket) entries so a future embedding decision is informed.

### 4.5 Integration recipes

**Download URL patterns**

```
Official v3 (fp32, direct-ort):  https://huggingface.co/Supertone/supertonic-3/resolve/main/onnx/vector_estimator.onnx
                                 …/onnx/{duration_predictor,text_encoder,vocoder}.onnx, tts.json, unicode_indexer.json
                                 …/voice_styles/M1.json   (only the voices you ship)
Official v2:                     https://huggingface.co/Supertone/supertonic-2/resolve/main/…
Archived mirror (pinned rev):    https://huggingface.co/supertone-oss-archive/supertonic-3/…
sherpa int8 (Android-friendly):  https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/sherpa-onnx-supertonic-3-tts-int8-2026-05-11.tar.bz2
```

**Rust, direct `ort`** (port of upstream `py/helper.py`; official Rust example
in the supertonic repo validates this shape):

```rust
// sessions: dp, text_enc, vec_est, vocoder (CPU EP, 2–4 threads each; share one OrtEnv)
fn synthesize(text: &str, lang: &str, style: &Style, steps: u32, speed: f32) -> Vec<f32> {
    let mut out = Vec::new();
    for chunk in chunk_text(text, max_len(lang)) {              // ≤300 (120 ko/ja), 0.3 s gaps
        let (ids, mask) = unicode_processor(&chunk, lang);     // "<lang>…</lang>", indexer.json
        let dur = dp.run!(inputs!["text_ids" => ids, "style_dp" => style.dp, "text_mask" => mask])? / speed;
        let text_emb = text_enc.run!(inputs!["text_ids" => ids, "style_ttl" => style.ttl, "text_mask" => mask])?;
        let latent_len = ceil(dur * 44_100.0 / (512.0*6.0));
        let mut xt = gaussian_noise([1, 144, latent_len]) * latent_mask(dur);
        for step in 0..steps {
            xt = vec_est.run!(inputs![
                "noisy_latent" => xt, "text_emb" => text_emb, "style_ttl" => style.ttl,
                "latent_mask" => lmask, "text_mask" => mask,
                "current_step" => [step as f32], "total_step" => [steps as f32]])?;
        }
        let wav = vocoder.run!(inputs!["latent" => xt])?;
        out.extend(trim(wav, dur));                            // + silence between chunks
    }
    out // 44_100 Hz f32 — assert against tts.json ae.sample_rate
}
```

```json
// style file → tensors (voice_styles/M*.json)
{ "style_ttl": [1, 50, 256], "style_dp": [1, 8, 16] }   // read "data" + "dims", one JSON per voice
```

**Rust, sherpa crate** (if you don't want to own chunking/masking):

```rust
use sherpa_onnx::{OfflineTtsSupertonicModelConfig, GenerationConfig};
let config = OfflineTtsConfig { model: OfflineTtsModelConfig {
    supertonic: OfflineTtsSupertonicModelConfig {
        duration_predictor: Some(p("duration_predictor.int8.onnx")),
        text_encoder:       Some(p("text_encoder.int8.onnx")),
        vector_estimator:   Some(p("vector_estimator.int8.onnx")),
        vocoder:            Some(p("vocoder.int8.onnx")),
        tts_json:           Some(p("tts.json")),
        unicode_indexer:    Some(p("unicode_indexer.bin")),
        voice_style:        Some(p("voice.bin")),
        ..Default::default() },
    num_threads: 2, ..Default::default() }, ..Default::default() };
let tts = OfflineTts::create(&config).unwrap();
let gen = GenerationConfig { sid: 6, num_steps: 8, speed: 1.05,
    extra: Some(HashMap::from([("lang".into(), json!("en"))])), ..Default::default() };
let audio = tts.generate_with_config(text, &gen, None::<fn(&[f32], f32) -> bool>).unwrap();
let sr = audio.sample_rate(); // 44100 per tts.json — assert, don't assume (see §4.2 ⚠)
```

**Kotlin Android, direct ORT** — Supertone's repo ships a Java example
(`java/`, ONNX Runtime Java) that maps 1:1 to Kotlin; sherpa's Kotlin API
example 13 is the alternative:

```kotlin
// direct: 4 OrtSessions from filesDir/models/supertonic-3/onnx/*.onnx (CPU EP)
// pipeline identical to Rust above: indexer → dp → text_encoder →
//   vec_est × steps (current_step/total_step as float tensors) → vocoder → trim
// chunk ≤300 chars (120 ko/ja); AudioTrack at 44_100 Hz PCM_FLOAT mono, MODE_STREAM
//
// sherpa: OfflineTtsSupertonicModelConfig(durationPredictor=…, textEncoder=…,
//   vectorEstimator=…, vocoder=…, ttsJson=…, unicodeIndexer=…, voiceStyle=…)
//   → tts.generateWithConfig(text, GenerationConfig(sid=…, speed=1.05f, numSteps=8,
//                                                 extra=mapOf("lang" to "en")))
```

**Verdict for Supertonic:** the only candidate whose *upstream* artefact is
already shaped like our runtime (official ONNX + Rust/Java examples, no G2P),
and the fastest (vendor RTF ~0.02 desktop; sherpa int8 129 MB v3 / 85 MB v2
is a very shippable Android download). Costs: 10 voices total, OpenRAIL-M
restrictions, archived upstream, and a 4-graph pipeline you must implement
twice (Rust+Kotlin) if you go direct-`ort` — sherpa avoids the duplication
at the price of a native-lib dependency.

---

## 5. Cross-engine architecture for openbot-alt

1. **One trait, three adapters.** `crates/ob-tts` (mirror `ob-stt`):
   ```rust
   pub trait TtsEngine: Send {
       fn sample_rate(&self) -> u32;                 // queried, never hard-coded per engine
       fn voices(&self) -> &[VoiceInfo];             // id, display name, lang, licence tag
       fn synthesize(&mut self, req: &TtsRequest) -> Result<Vec<f32>>;  // blocking, worker thread
   }
   pub struct TtsRequest { pub text: String, pub voice: String,
                           pub speed: f32, pub steps: Option<u32> /* supertonic/pocket */ }
   ```
   Engine quirks stay in adapters: Kokoro (phonemise → ≤510-token chunks →
   style-row select), Pocket (reference WAV per voice, no speed, chunk
   callback diffing), Supertonic (unicode-process → ≤300-char chunks →
   duration/speed → denoising loop). Streaming: `synthesize` + optional
   `FnMut(&[f32])` sink; only Pocket fills it frame-true, others flush per chunk.

2. **Model store layout** (shared shape desktop/Android):
   ```
   <data_dir>/models/
     kokoro-v1.0/        model_quantized.onnx  tokenizer.json  voices/af_heart.bin …
     supertonic-3/       onnx/{4 graphs,tts.json,unicode_indexer.json}  voice_styles/M1.json …
     pocket-tts-int8/    {5 onnx, vocab.json, token_scores.json}  voices/jane.wav …
     manifest/<engine>.json   {files:[{path,url,sha256,size}], licence, version}
   ```
   Downloader (existing `reqwest` on desktop; OkHttp/WorkManager on Android):
   stream to `.part`, verify sha256 from the manifest, atomic rename, resumable
   via Range where the host allows (HF `resolve` redirects support it).

3. **Prefer sherpa-onnx library bindings when an adapter gets hairy.**
   sherpa covers all three engines with one `OfflineTts` API in Rust
   (`sherpa-onnx` crate, examples for kokoro/pocket/supertonic in-tree) and
   Kotlin (AAR + `OfflineTts`, Android TTS app examples 9/10/13). Trade-off:
   native lib (~tens of MB per ABI), build-time fetch of prebuilt libs, and
   less control (quants are theirs). Direct-`ort` trade-off: full control of
   quants/files, but you own G2P (Kokoro), the FlowLM loop (Pocket), or the
   chunk/mask/denoise glue (Supertonic) — twice (Rust + Kotlin).

4. **License hygiene in the model manifest:** record per-engine (`Apache-2.0` /
   OpenRAIL-M / `CC-BY-4.0`+per-voice) and per-voice (Pocket) licence strings,
   plus the GPL-3.0 note if the Kokoro build links espeak-ng. The existing
   top-level `NOTICE` is the place to accumulate these.

---

## 6. Risks and open questions (verify before committing)

| # | Question | How to close it |
|---|---|---|
| 1 | Supertonic sherpa sample rate: docs say 24 kHz, upstream `tts.json` says 44.1 kHz. | Print `audio.sample_rate()` in the sherpa smoke test; assert == `tts.json` `ae.sample_rate`. |
| 2 | Supertonic sid→voice order in sherpa `voice.bin`. | Synthesise one line per sid 0–9, match against official `F1…M5.json` renders; pin mapping in a test. |
| 3 | Kokoro style-row off-by-one (`pack[n]` vs `pack[n-1]`) across exports. | A/B both rows against a hexgrad reference WAV (spectral/ear check) for the exact export you ship. |
| 4 | Kokoro int8/quantised quality drop. | thewh1teagle measures spectral correlation vs fp32: fp16 0.999, int8 0.916 (v1.0). Listen-test `model_quantized.onnx` (92 MB) vs fp16 on target voices; check `speed` dtype per file. |
| 5 | Pocket on Android: RTF of sherpa int8 100M on a real phone; callback delta vs cumulative semantics. | Benchmark on lowest-spec target device before any Pocket commitment; diff callback buffers in a harness. |
| 6 | Pocket tiny checkpoints (18M/7M/2M) have no ONNX/sherpa export. | Watch sherpa releases / KevinAHM bundles; or export yourself from safetensors (gated download for *development* is fine). |
| 7 | Gated Pocket weights can't be app-downloaded from HF. | Mirror via project release (sherpa tarball) with attribution; never deep-link `kyutai/pocket-tts` from the downloader. |
| 8 | Supertonic upstream archived (Jul 2026); Voice Builder gone. | Pin `supertone-oss-archive` revs + sha256 manifest; treat weights as frozen artefacts. |
| 9 | Kokoro G2P fidelity/licensing split (Misaki vs lexicon vs espeak-GPL). | Listening test with `misaki-rs` (desktop) vs sherpa lexicon vs piper-phonemize on names/numbers-heavy assistant text; decide GPL posture explicitly. |
| 10 | Android download size budgets: Kokoro q8f16 86 MB vs quantized 92 MB; Supertonic-3 int8 129 MB; Pocket int8 98 MB (+voices). | Pick quants by measured RTF/quality on device (§1 table), not by MB alone — f16-activation graphs are often *slower* on CPU EP/ARM. |

---

## 7. Sources (accessed 2026-12-13)

- Kokoro upstream: <https://huggingface.co/hexgrad/Kokoro-82M> (`VOICES.md`, `config.json`, tree API),
  <https://github.com/hexgrad/kokoro> (`kokoro/pipeline.py`, `examples/export.py`),
  <https://github.com/hexgrad/misaki>.
- Kokoro ONNX: <https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX> (tree API: exact file sizes),
  <https://github.com/thewh1teagle/kokoro-onnx> (release `model-files-v1.1` asset sizes, runtime source),
  <https://github.com/taylorchu/kokoro-onnx> (quantised exports).
- Kokoro sherpa: <https://k2-fsa.github.io/sherpa/onnx/tts/pretrained_models/kokoro.html>,
  sherpa-onnx GitHub release `tts-models` asset list (sizes via API).
- Pocket TTS: <https://kyutai.org/pocket-tts>, <https://kyutai-labs.github.io/pocket-tts>,
  <https://github.com/kyutai-labs/pocket-tts> (README incl. Rust binary + voice list),
  <https://huggingface.co/kyutai/pocket-tts> (tree API: checkpoint/embedding sizes, gated CC-BY-4.0),
  <https://huggingface.co/kyutai/tts-voices> (per-collection voice licences),
  transformers.js Pocket TTS docs (KV-cache voice format).
- Pocket ONNX/sherpa: <https://k2-fsa.github.io/sherpa/onnx/tts/pocket.html>,
  <https://github.com/KevinAHM/pocket-tts-onnx-export>, sherpa-onnx C/Rust/Kotlin TTS docs
  (`tts.dox`, `rust-api-examples/examples/{pocket_tts,supertonic_tts}.rs`).
- Supertonic: <https://huggingface.co/Supertone/supertonic-2> and `…/supertonic-3`
  (tree API: exact ONNX/voice-style sizes, OpenRAIL-M LICENSE),
  <https://github.com/supertone-inc/supertonic> → `supertone-oss-archive/supertonic`
  (README: v1/v2/v3 table, archive notice; `py/helper.py` + `py/example_onnx.py`:
  the 4-graph contract, chunking, style JSON dims),
  <https://k2-fsa.github.io/sherpa/onnx/tts/supertonic.html>.
- Runtimes: <https://ort.pyke.io> (`ort` 2.0-rc), sherpa-onnx Rust crate docs
  (`docs.rs/sherpa-onnx`, static-link setup), ONNX Runtime Android Maven
  (`com.microsoft.onnxruntime:onnxruntime-android`), sherpa-onnx Android
  (`android/SherpaOnnxTts`, `SherpaOnnxTtsEngine`, Kotlin `Tts.kt`).
