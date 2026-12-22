//! What a failed call says about itself, as JSON.

use std::sync::OnceLock;

use base64::{Engine as _, engine::general_purpose};
use bytes::Bytes;
use prost::Message;
use prost_reflect::{DescriptorPool, DynamicMessage};
use rustman_core::domain::grpc::code_name;
use serde_json::{Value, json};
use tonic::Status;

/// `google.rpc.Status`, which `grpc-status-details-bin` holds.
#[derive(Clone, PartialEq, prost::Message)]
struct Details {
    #[prost(message, repeated, tag = "3")]
    details: Vec<Detail>,
}

/// `google.protobuf.Any`.
#[derive(Clone, PartialEq, prost::Message)]
struct Detail {
    #[prost(string, tag = "1")]
    type_url: String,
    #[prost(bytes = "vec", tag = "2")]
    value: Vec<u8>,
}

/// `status` as JSON, with its details decoded where `pool` or the usual
/// error messages describe them.
pub(super) fn body(status: &Status, code: u16, pool: &DescriptorPool) -> Vec<u8> {
    let mut out = json!({
        "code": code,
        "status": code_name(code),
        "message": status.message(),
    });
    let details = Details::decode(Bytes::copy_from_slice(status.details())).unwrap_or_default();
    if !details.details.is_empty() {
        out["details"] = details
            .details
            .iter()
            .map(|detail| detail_json(detail, pool))
            .collect();
    }
    serde_json::to_vec_pretty(&out).unwrap_or_default()
}

fn detail_json(detail: &Detail, pool: &DescriptorPool) -> Value {
    let name = detail.type_url.rsplit('/').next().unwrap_or_default();
    let described = pool
        .get_message_by_name(name)
        .or_else(|| usual_errors().get_message_by_name(name))
        .and_then(|kind| DynamicMessage::decode(kind, detail.value.as_slice()).ok())
        .and_then(|message| to_json(&message).ok());
    match described {
        Some(Value::Object(fields)) => {
            let mut out = json!({ "@type": detail.type_url });
            if let Some(object) = out.as_object_mut() {
                object.extend(fields);
            }
            out
        }
        Some(value) => json!({ "@type": detail.type_url, "value": value }),
        None => json!({
            "@type": detail.type_url,
            "value": general_purpose::STANDARD.encode(&detail.value),
        }),
    }
}

/// JSON as protobuf defines it, with the fields that are at their default
/// written out: a missing count and a count of 0 should not look the same.
pub(super) fn to_json(message: &DynamicMessage) -> Result<Value, serde_json::Error> {
    let options = prost_reflect::SerializeOptions::new().skip_default_fields(false);
    message.serialize_with_options(serde_json::value::Serializer, &options)
}

fn usual_errors() -> &'static DescriptorPool {
    static POOL: OnceLock<DescriptorPool> = OnceLock::new();
    POOL.get_or_init(|| {
        let source = include_str!("error_details.proto");
        protox::file::File::from_source("error_details.proto", source)
            .ok()
            .and_then(|file| {
                let mut pool = DescriptorPool::global();
                pool.add_file_descriptor_proto(file.file_descriptor_proto().clone())
                    .ok()?;
                Some(pool)
            })
            .unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_error_details_are_described() {
        for name in ["BadRequest", "ErrorInfo", "RetryInfo", "Help"] {
            let name = format!("google.rpc.{name}");
            assert!(usual_errors().get_message_by_name(&name).is_some());
        }
    }
}
