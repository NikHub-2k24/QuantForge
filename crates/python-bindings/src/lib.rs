//! Python bindings crate for QuantForge (PyO3 + maturin planned for Milestone 2+).
//!
//! Kept free of `libpython` linkage during Milestone 1 so `cargo test --workspace`
//! runs identically across Linux and Windows CI runners before the PyO3 FFI surface
//! is stabilized.

/// Metadata describing the planned Python binding surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindingMetadata {
    pub crate_name: &'static str,
    pub version: &'static str,
    pub pyo3_enabled: bool,
}

pub const METADATA: BindingMetadata = BindingMetadata {
    crate_name: "quantforge-python-bindings",
    version: env!("CARGO_PKG_VERSION"),
    pyo3_enabled: false,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_reports_scaffold_state() {
        const { assert!(!METADATA.pyo3_enabled) };
        assert_eq!(METADATA.crate_name, "quantforge-python-bindings");
    }
}
