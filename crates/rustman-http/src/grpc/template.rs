//! An example message for a method's input.

use prost_reflect::{Cardinality, FieldDescriptor, Kind, MessageDescriptor};
use serde_json::{Map, Value, json};

/// How deep messages in messages are written out.
const MAX_DEPTH: usize = 8;
/// Fields written at most: messages that share wide messages grow fast.
const MAX_FIELDS: usize = 2_000;

/// Every field of `message` with an empty value, as indented JSON. A message
/// inside itself is left out, and so are all but the first field of a `oneof`.
pub(super) fn of(message: &MessageDescriptor) -> String {
    let mut template = Template {
        path: Vec::new(),
        fields_left: MAX_FIELDS,
    };
    let value = template.message(message).unwrap_or_else(|| json!({}));
    serde_json::to_string_pretty(&value).unwrap_or_default()
}

struct Template {
    path: Vec<String>,
    fields_left: usize,
}

impl Template {
    fn message(&mut self, message: &MessageDescriptor) -> Option<Value> {
        let name = message.full_name();
        if let Some(known) = well_known(name) {
            return known;
        }
        if self.path.len() == MAX_DEPTH || self.path.iter().any(|outer| outer == name) {
            return None;
        }
        self.path.push(name.to_owned());
        let mut out = Map::new();
        for field in message.fields() {
            if self.fields_left == 0 {
                break;
            }
            self.fields_left -= 1;
            let is_first_choice = field
                .containing_oneof()
                .is_none_or(|choice| choice.fields().next().as_ref() == Some(&field));
            if !is_first_choice {
                continue;
            }
            if let Some(value) = self.field(&field) {
                out.insert(field.json_name().to_owned(), value);
            }
        }
        self.path.pop();
        Some(Value::Object(out))
    }

    fn field(&mut self, field: &FieldDescriptor) -> Option<Value> {
        if field.is_map() {
            return Some(json!({}));
        }
        let value = match field.kind() {
            Kind::Message(message) => self.message(&message),
            Kind::Enum(kind) => Some(json!(kind.default_value().name())),
            Kind::Bool => Some(json!(false)),
            Kind::String | Kind::Bytes => Some(json!("")),
            Kind::Int64 | Kind::Uint64 | Kind::Sint64 | Kind::Fixed64 | Kind::Sfixed64 => {
                Some(json!("0"))
            }
            Kind::Double
            | Kind::Float
            | Kind::Int32
            | Kind::Uint32
            | Kind::Sint32
            | Kind::Fixed32
            | Kind::Sfixed32 => Some(json!(0)),
        };
        if field.cardinality() == Cardinality::Repeated {
            return Some(Value::Array(value.into_iter().collect()));
        }
        value
    }
}

/// The JSON of types that have a form of their own. The inner `None` is for
/// those with no empty value that could be sent.
fn well_known(name: &str) -> Option<Option<Value>> {
    Some(match name.strip_prefix("google.protobuf.")? {
        "Timestamp" => Some(json!("1970-01-01T00:00:00Z")),
        "Duration" => Some(json!("0s")),
        "Struct" | "Empty" => Some(json!({})),
        "ListValue" => Some(json!([])),
        "FieldMask" | "StringValue" | "BytesValue" => Some(json!("")),
        "BoolValue" => Some(json!(false)),
        "Int64Value" | "UInt64Value" => Some(json!("0")),
        "Int32Value" | "UInt32Value" | "FloatValue" | "DoubleValue" => Some(json!(0)),
        "Any" | "Value" => None,
        _ => return None,
    })
}
