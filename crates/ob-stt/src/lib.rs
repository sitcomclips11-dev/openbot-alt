//! Fully-local STT for OpenBot Alt.
//!
//! Model: Cohere Transcribe 2.0 Nano, 450M params, Apache-2.0
//! (`CohereLabs/cohere-transcribe-2.0-nano`), ONNX weights from
//! `onnx-community/cohere-transcribe-2.0-nano-ONNX` — lowest usable
//! quantisation, CPU execution, auto-downloaded after first install.
//! Desktop runtime (Rust): ONNX Runtime via `ort` crate (feature `onnx`).
//! Android runtime (Kotlin): ONNX Runtime Android (`ai.onnxruntime`).
//! See docs/research-cohere-stt.md for tensor/preprocessing specifics.

pub mod download;
pub mod engine;
pub mod mel;
pub mod vad;

pub use engine::{CohereEngine, Transcriber, Transcript, Word};
#[cfg(feature = "onnx")]
pub use engine::shared_ort_env;
pub use vad::{AlwaysOnCleanMode, EnergyVad, LevelMeter, SpeechSegmenter, VadConfig, VadEvent};

#[derive(Debug, thiserror::Error)]
pub enum SttError {
    #[error("STT model not downloaded (run download first)")]
    ModelNotDownloaded,
    #[error("ONNX engine unavailable in this build (enable feature `onnx`)")]
    EngineUnavailable,
    #[error("audio too short/silent")]
    TooShort,
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}
pub type Result<T> = std::result::Result<T, SttError>;

pub fn models_root() -> std::path::PathBuf {
    crate::data_dir_path().join("models").join("cohere-transcribe-2.0-nano")
}

pub fn data_dir_path() -> std::path::PathBuf {
    directories::ProjectDirs::from("run", "openbot-alt", "openbot-alt")
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from(".openbot-alt"))
}
