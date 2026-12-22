#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvCompare {
    pub left: Option<String>,
    pub right: Option<String>,
    pub error: Option<String>,
    pub acknowledged: bool,
}

impl EnvCompare {
    pub fn starting_with(active: Option<&str>, all: &[String]) -> Self {
        let left = active.map(str::to_owned).or_else(|| all.first().cloned());
        let right = all
            .iter()
            .find(|id| Some(id.as_str()) != left.as_deref())
            .cloned();
        Self {
            left,
            right,
            error: None,
            acknowledged: false,
        }
    }

    pub fn pair(&self) -> Option<(&str, &str)> {
        match (self.left.as_deref(), self.right.as_deref()) {
            (Some(left), Some(right)) if left != right => Some((left, right)),
            _ => None,
        }
    }
}
