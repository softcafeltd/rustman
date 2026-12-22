//! HTTP Archive (HAR 1.2) files, as browsers and proxies save them.

mod export;
mod import;
mod multipart;
mod sent;

pub use export::{export, run};
pub use import::{HarOptions, import};
pub use sent::{from_history, sent};

/// Written in place of a credential.
const MASKED: &str = "***";

#[cfg(test)]
mod tests;
