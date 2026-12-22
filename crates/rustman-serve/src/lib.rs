//! Servers Rustman runs on this computer. Every one listens on
//! `127.0.0.1` only.

mod listener;
mod mock;

pub use listener::{Listener, MAX_CONNECTIONS};
pub use mock::{MAX_BODY, MockServer, ServeEvent};
