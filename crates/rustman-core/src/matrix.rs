use std::collections::BTreeSet;

use crate::domain::environment::AppEnvironment;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    Missing,
    Value {
        value: String,
        secret: bool,
        enabled: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub cells: Vec<Cell>,
}

impl Row {
    pub fn has_missing(&self) -> bool {
        self.cells.iter().any(|cell| *cell == Cell::Missing)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matrix {
    pub environments: Vec<(String, String)>,
    pub rows: Vec<Row>,
}

pub fn build(environments: &[AppEnvironment]) -> Matrix {
    let names: BTreeSet<&str> = environments
        .iter()
        .flat_map(|environment| environment.all_values().map(|(name, _)| name.as_str()))
        .collect();
    let rows = names
        .into_iter()
        .map(|name| Row {
            name: name.to_owned(),
            cells: environments
                .iter()
                .map(|environment| match environment.value_of(name) {
                    Some(value) => Cell::Value {
                        value: value.clone(),
                        secret: environment.secret.contains(name),
                        enabled: environment.is_enabled(name),
                    },
                    None => Cell::Missing,
                })
                .collect(),
        })
        .collect();
    Matrix {
        environments: environments
            .iter()
            .map(|environment| (environment.id.clone(), environment.name.clone()))
            .collect(),
        rows,
    }
}
