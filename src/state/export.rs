/// An export held back because it contains the values of `names`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingExport {
    pub file_name: String,
    pub title: &'static str,
    pub json: String,
    pub names: Vec<String>,
}

/// The open "Export history" dialog.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryExport {
    pub include_secrets: bool,
}
