use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use regex::{NoExpand, Regex, RegexBuilder};

use crate::domain::collection::Collection;
use crate::domain::collection::SavedRequest;
use crate::domain::group::Group;
use crate::domain::request::KeyValue;
use crate::secrets::CREDENTIAL_HEADERS;
use crate::store::Change;

const PATTERN_SIZE_LIMIT: usize = 1 << 20;
const SNIPPET_RADIUS: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    Collection(String),
    Group(String),
    Request(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Key,
    Value,
    Description,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    Url,
    Body,
    GraphqlVariables,
    PreRequestScript,
    TestScript,
    Param(usize, Part),
    Header(usize, Part),
    PathVariable(usize, Part),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Slot {
    pub target: Target,
    pub field: Field,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub slot: Slot,
    pub collection_id: String,
    pub line: usize,
    pub snippet: String,
    pub range: Range<usize>,
    pub matches: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Haystack<'a> {
    pub collections: &'a [Collection],
    pub groups: &'a [Group],
    pub requests: &'a [&'a SavedRequest],
}

impl<'a> Haystack<'a> {
    pub fn new(
        collections: &'a [Collection],
        groups: &'a [Group],
        requests: &'a [&'a SavedRequest],
    ) -> Self {
        Self {
            collections,
            groups,
            requests,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Query {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub collection_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SearchError {
    #[error("Enter text to find")]
    EmptyPattern,
    #[error("Invalid pattern: {0}")]
    Pattern(String),
    #[error("The pattern matches empty text")]
    MatchesEmpty,
    #[error("Replacing would leave \"{0}\" with an empty name")]
    EmptyName(String),
}

impl Query {
    fn compile(&self) -> Result<Regex, SearchError> {
        if self.pattern.is_empty() {
            return Err(SearchError::EmptyPattern);
        }
        let body = if self.regex {
            self.pattern.clone()
        } else {
            regex::escape(&self.pattern)
        };
        let source = if self.whole_word {
            format!(r"\b(?:{body})\b")
        } else {
            body
        };
        let compiled = RegexBuilder::new(&source)
            .case_insensitive(!self.case_sensitive)
            .size_limit(PATTERN_SIZE_LIMIT)
            .dfa_size_limit(PATTERN_SIZE_LIMIT)
            .build()
            .map_err(|error| SearchError::Pattern(error.to_string()))?;
        if compiled.is_match("") {
            return Err(SearchError::MatchesEmpty);
        }
        Ok(compiled)
    }

    fn in_scope(&self, collection_id: &str) -> bool {
        self.collection_id
            .as_deref()
            .is_none_or(|wanted| wanted == collection_id)
    }
}

pub fn find(haystack: &Haystack, query: &Query) -> Result<Vec<Hit>, SearchError> {
    let pattern = query.compile()?;
    let mut hits = Vec::new();
    for collection in haystack.collections {
        if query.in_scope(&collection.id) {
            push_hit(
                &pattern,
                &mut hits,
                Target::Collection(collection.id.clone()),
                Field::Name,
                &collection.id,
                &collection.name,
            );
        }
    }
    for group in haystack.groups {
        let Some(collection_id) = collection_of_group(haystack, &group.id) else {
            continue;
        };
        if query.in_scope(collection_id) {
            push_hit(
                &pattern,
                &mut hits,
                Target::Group(group.id.clone()),
                Field::Name,
                collection_id,
                &group.name,
            );
        }
    }
    for &request in haystack.requests {
        if !query.in_scope(&request.collection_id) {
            continue;
        }
        for (field, text) in request_fields(request) {
            push_hit(
                &pattern,
                &mut hits,
                Target::Request(request.id.clone()),
                field,
                &request.collection_id,
                text,
            );
        }
    }
    Ok(hits)
}

pub fn replace(
    haystack: &Haystack,
    query: &Query,
    replacement: &str,
    selected: &[Slot],
) -> Result<Vec<Change>, SearchError> {
    let pattern = query.compile()?;
    let mut fields_by_target: HashMap<&Target, Vec<Field>> = HashMap::new();
    for slot in selected {
        fields_by_target
            .entry(&slot.target)
            .or_default()
            .push(slot.field);
    }
    let substitute = |text: &str| -> Option<String> {
        let replaced = if query.regex {
            pattern.replace_all(text, replacement)
        } else {
            pattern.replace_all(text, NoExpand(replacement))
        };
        match replaced {
            Cow::Owned(changed) => Some(changed),
            Cow::Borrowed(_) => None,
        }
    };
    let mut changes = Vec::new();
    for collection in haystack.collections {
        if let Some(name) = renamed(
            &fields_by_target,
            &Target::Collection(collection.id.clone()),
            &collection.name,
            &substitute,
        )? {
            changes.push(Change::RenameCollection {
                id: collection.id.clone(),
                name,
            });
        }
    }
    for group in haystack.groups {
        if let Some(name) = renamed(
            &fields_by_target,
            &Target::Group(group.id.clone()),
            &group.name,
            &substitute,
        )? {
            changes.push(Change::RenameGroup {
                id: group.id.clone(),
                name,
            });
        }
    }
    for &request in haystack.requests {
        let Some(fields) = fields_by_target.get(&Target::Request(request.id.clone())) else {
            continue;
        };
        let mut edited = request.clone();
        let mut changed = false;
        for field in fields {
            let Some(text) = field_mut(&mut edited, *field) else {
                continue;
            };
            if let Some(replaced) = substitute(text) {
                if *field == Field::Name && replaced.trim().is_empty() {
                    return Err(SearchError::EmptyName(request.name.clone()));
                }
                *text = replaced;
                changed = true;
            }
        }
        if changed {
            changes.push(Change::PutRequest(Box::new(edited)));
        }
    }
    Ok(changes)
}

fn renamed(
    fields_by_target: &HashMap<&Target, Vec<Field>>,
    target: &Target,
    name: &str,
    substitute: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<String>, SearchError> {
    if !fields_by_target.contains_key(target) {
        return Ok(None);
    }
    match substitute(name) {
        Some(replaced) if replaced.trim().is_empty() => {
            Err(SearchError::EmptyName(name.to_owned()))
        }
        other => Ok(other),
    }
}

fn collection_of_group<'a>(haystack: &Haystack<'a>, group_id: &str) -> Option<&'a str> {
    let mut current = haystack.groups.iter().find(|group| group.id == group_id)?;
    for _ in 0..=haystack.groups.len() {
        if current.parent_is_collection {
            return haystack
                .collections
                .iter()
                .find(|collection| collection.id == current.parent_id)
                .map(|collection| collection.id.as_str());
        }
        current = haystack
            .groups
            .iter()
            .find(|group| group.id == current.parent_id)?;
    }
    None
}

fn is_credential_header(row: &KeyValue) -> bool {
    CREDENTIAL_HEADERS
        .iter()
        .any(|name| name.eq_ignore_ascii_case(row.key.trim()))
}

fn request_fields(request: &SavedRequest) -> Vec<(Field, &str)> {
    let mut fields = vec![
        (Field::Name, request.name.as_str()),
        (Field::Url, request.url.as_str()),
        (Field::Body, request.body.as_str()),
        (Field::GraphqlVariables, request.graphql_variables.as_str()),
        (Field::PreRequestScript, request.pre_request_script.as_str()),
        (Field::TestScript, request.test_script.as_str()),
    ];
    for (index, row) in request.params.iter().enumerate() {
        push_row(&mut fields, |part| Field::Param(index, part), row, true);
    }
    for (index, row) in request.headers.iter().enumerate() {
        push_row(
            &mut fields,
            |part| Field::Header(index, part),
            row,
            !is_credential_header(row),
        );
    }
    for (index, row) in request.path_variables.iter().enumerate() {
        push_row(
            &mut fields,
            |part| Field::PathVariable(index, part),
            row,
            true,
        );
    }
    fields.retain(|(_, text)| !text.is_empty());
    fields
}

fn push_row<'a>(
    fields: &mut Vec<(Field, &'a str)>,
    field: impl Fn(Part) -> Field,
    row: &'a KeyValue,
    value_searchable: bool,
) {
    fields.push((field(Part::Key), row.key.as_str()));
    if value_searchable {
        fields.push((field(Part::Value), row.value.as_str()));
    }
    fields.push((field(Part::Description), row.description.as_str()));
}

fn field_mut(request: &mut SavedRequest, field: Field) -> Option<&mut String> {
    match field {
        Field::Name => Some(&mut request.name),
        Field::Url => Some(&mut request.url),
        Field::Body => Some(&mut request.body),
        Field::GraphqlVariables => Some(&mut request.graphql_variables),
        Field::PreRequestScript => Some(&mut request.pre_request_script),
        Field::TestScript => Some(&mut request.test_script),
        Field::Param(index, part) => row_part(request.params.get_mut(index)?, part, true),
        Field::PathVariable(index, part) => {
            row_part(request.path_variables.get_mut(index)?, part, true)
        }
        Field::Header(index, part) => {
            let row = request.headers.get_mut(index)?;
            let value_searchable = !is_credential_header(row);
            row_part(row, part, value_searchable)
        }
    }
}

fn row_part(row: &mut KeyValue, part: Part, value_searchable: bool) -> Option<&mut String> {
    match part {
        Part::Key => Some(&mut row.key),
        Part::Value if value_searchable => Some(&mut row.value),
        Part::Value => None,
        Part::Description => Some(&mut row.description),
    }
}

fn push_hit(
    pattern: &Regex,
    hits: &mut Vec<Hit>,
    target: Target,
    field: Field,
    collection_id: &str,
    text: &str,
) {
    let mut found = pattern.find_iter(text);
    let Some(first) = found.next() else {
        return;
    };
    let matches = 1 + found.count();
    let line = text[..first.start()].matches('\n').count() + 1;
    let line_start = text[..first.start()]
        .rfind('\n')
        .map_or(0, |index| index + 1);
    let line_end = text[first.start()..]
        .find('\n')
        .map_or(text.len(), |index| first.start() + index);
    let line_text = &text[line_start..line_end];
    let range = first.start() - line_start..first.end().min(line_end) - line_start;
    let (snippet, range) = window(line_text, range);
    hits.push(Hit {
        slot: Slot { target, field },
        collection_id: collection_id.to_owned(),
        line,
        snippet,
        range,
        matches,
    });
}

fn window(line: &str, range: Range<usize>) -> (String, Range<usize>) {
    let mut start = range.start.saturating_sub(SNIPPET_RADIUS);
    while !line.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (range.end + SNIPPET_RADIUS).min(line.len());
    while !line.is_char_boundary(end) {
        end += 1;
    }
    (
        line[start..end].to_owned(),
        range.start - start..range.end - start,
    )
}
