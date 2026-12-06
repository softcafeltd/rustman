#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecFormat {
    OpenApi3,
    Swagger2,
}

impl SpecFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenApi3 => "openapi3",
            Self::Swagger2 => "swagger2",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "openapi3" => Some(Self::OpenApi3),
            "swagger2" => Some(Self::Swagger2),
            _ => None,
        }
    }
}

/// An OpenAPI or Swagger document a collection's responses are checked
/// against, kept as the text it was imported from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiSpec {
    pub id: String,
    pub collection_id: String,
    pub name: String,
    pub format: SpecFormat,
    pub source: String,
    pub imported_at: i64,
}

impl ApiSpec {
    pub fn new(
        collection_id: impl Into<String>,
        name: impl Into<String>,
        format: SpecFormat,
        source: impl Into<String>,
        imported_at: i64,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            collection_id: collection_id.into(),
            name: name.into(),
            format,
            source: source.into(),
            imported_at,
        }
    }

    pub fn file_extension(&self) -> &'static str {
        if self.source.trim_start().starts_with('{') {
            "json"
        } else {
            "yaml"
        }
    }
}
