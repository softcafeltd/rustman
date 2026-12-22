//! What the gRPC editor knows about the service it calls.

use rustman_http::grpc::GrpcMethod;

#[derive(Default)]
pub struct GrpcPanel {
    pub methods: Vec<GrpcMethod>,
    pub is_loading: bool,
    /// Why the methods couldn't be read.
    pub problem: Option<String>,
}

/// Rows of the method list; typing finds the others.
const MAX_LISTED: usize = 200;

impl GrpcPanel {
    pub fn method(&self, path: &str) -> Option<&GrpcMethod> {
        self.methods.iter().find(|method| method.path == path)
    }

    /// The methods that match what was typed: all of them until something
    /// is, and once it names one.
    pub fn listed<'a>(&'a self, typed: &'a str) -> impl Iterator<Item = &'a GrpcMethod> {
        let typed = typed.trim().to_lowercase();
        let is_chosen = self
            .methods
            .iter()
            .any(|method| method.path.to_lowercase() == typed);
        self.methods
            .iter()
            .filter(move |method| is_chosen || method.path.to_lowercase().contains(&typed))
            .take(MAX_LISTED)
    }

    /// Whether `message` can be replaced by an example: it is blank or is
    /// one that was filled in and never edited.
    pub fn is_untouched(&self, message: &str) -> bool {
        let message = message.trim();
        message.is_empty() || self.methods.iter().any(|method| method.template == message)
    }
}
