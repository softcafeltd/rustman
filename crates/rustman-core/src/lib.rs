//! Rustman's domain model, the pure helpers every other crate shares, and
//! the ports the others implement: [`run::HttpTransport`],
//! [`script::ScriptHost`] and the [`store`] traits. Nothing here performs
//! I/O.

pub mod baseline;
pub mod batch;
pub mod bulk;
pub mod capture;
pub mod checks;
pub mod compare;
pub mod contract;
pub mod diff;
pub mod domain;
pub mod dynamic;
pub mod example;
pub mod flow;
pub mod history_mask;
pub mod iteration;
pub mod json_path;
pub mod jwt;
pub mod leaks;
pub mod load;
pub mod matrix;
pub mod mime;
pub mod mock;
pub mod past_run;
pub mod retry;
pub mod run;
pub mod schema;
pub mod script;
pub mod script_chain;
pub mod script_snippets;
pub mod search;
pub mod secrets;
pub mod sse;
pub mod store;
pub mod template;
pub mod text;
pub mod time;
pub mod url;
