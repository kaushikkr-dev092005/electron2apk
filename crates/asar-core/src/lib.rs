pub mod analyzer;
pub mod asar;

pub use analyzer::{
    analyze_dir, resolve_input, stage_input, AppManifest, CapabilityItem, CapabilityStatus,
    CompatibilityReport, ElectronInputKind, StagedApp, StartupViability,
};
pub use asar::{extract_asar, inspect_asar, pack_asar, AsarArchiveInfo, AsarEntry, AsarExtractReport};

#[derive(Debug, thiserror::Error)]
pub enum AsarError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Invalid ASAR archive: {0}")]
    InvalidArchive(String),
    #[error("Unsupported Electron input path: {0}")]
    UnsupportedInput(String),
}
