//! Rustman's import and export formats. Pure functions over the domain
//! model: no I/O beyond what the caller hands in.

pub mod codegen;
pub mod curl;
mod grpcurl;
pub mod har;
pub mod html;
pub mod import;
pub mod report;
