//! Errors returned when initializing or managing the audio backend.

use std::io;

use thiserror::Error;

/// Result type for `wrenn-audio` operations.
pub type Result<T> = std::result::Result<T, Error>;

/// Errors that can occur when creating an audio player backend.
#[derive(Debug, Error)]
pub enum Error {
    /// `mpv_create()` returned null.
    ///
    /// Libmpv requires the process C locale `LC_NUMERIC` to be `"C"` (the default in a plain Rust
    /// binary, though GUI toolkits or C libraries that call `setlocale(LC_ALL, "")` can change it).
    #[error(
        "failed to create libmpv handle: ensure C locale LC_NUMERIC is set to \"C\" (or check available memory)"
    )]
    CreateFailed,

    /// The loaded `libmpv` shared library major API version does not match the linked headers.
    #[error("libmpv API version mismatch: linked {linked:#x}, loaded {loaded:#x}")]
    VersionMismatch { linked: u64, loaded: u64 },

    /// Configuring options or initializing libmpv failed.
    #[error("failed to initialize libmpv: {0}")]
    Init(String),

    /// Spawning the background player thread failed.
    #[error("failed to spawn audio player thread: {0}")]
    ThreadSpawn(#[from] io::Error),
}
