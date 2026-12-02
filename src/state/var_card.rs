use rustman_core::domain::environment::Scope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarTarget {
    Environment,
    Collection,
    Globals,
}

impl VarTarget {
    pub fn label(self) -> &'static str {
        match self {
            Self::Environment => "Environment",
            Self::Collection => "Collection",
            Self::Globals => "Globals",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarCard {
    pub tab_id: String,
    pub field: String,
    pub name: String,
    pub value: Option<String>,
    pub scope: Scope,
    pub draft: String,
    pub target: Option<VarTarget>,
    pub targets: Vec<VarTarget>,
    pub secret: bool,
    pub revealed: bool,
}

impl VarCard {
    pub fn is_for(&self, tab_id: &str, field: &str) -> bool {
        self.tab_id == tab_id && self.field == field
    }

    pub fn editable(&self) -> bool {
        self.scope != Scope::Dynamic && (self.scope != Scope::Undefined || self.target.is_some())
    }

    pub fn masked(&self) -> bool {
        self.secret && !self.revealed
    }

    pub fn can_choose_secret(&self) -> bool {
        self.scope == Scope::Undefined && matches!(self.target, Some(VarTarget::Collection | VarTarget::Globals))
    }

    pub fn edited(&self) -> bool {
        self.draft != self.value.as_deref().unwrap_or_default()
    }
}

pub fn url_field() -> String {
    "url".to_owned()
}

pub fn param_field(row_id: &str) -> String {
    format!("param:{row_id}")
}

pub fn header_field(row_id: &str) -> String {
    format!("header:{row_id}")
}

pub fn auth_field(label: &str) -> String {
    format!("auth:{label}")
}

pub fn param_key_field(row_id: &str) -> String {
    format!("param_key:{row_id}")
}

pub fn header_key_field(row_id: &str) -> String {
    format!("header_key:{row_id}")
}

pub fn form_key_field(row_id: &str) -> String {
    format!("form_key:{row_id}")
}

pub fn form_value_field(row_id: &str) -> String {
    format!("form_value:{row_id}")
}

pub fn body_field() -> String {
    "body".to_owned()
}

pub fn graphql_query_field() -> String {
    "graphql_query".to_owned()
}

pub fn graphql_variables_field() -> String {
    "graphql_variables".to_owned()
}
