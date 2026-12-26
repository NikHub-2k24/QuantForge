//! Optional Python extension. Default Rust builds require no Python installation.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(feature = "python")]
mod bindings;
