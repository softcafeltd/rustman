//! A gRPC request as a `grpcurl` command.

use rustman_core::domain::grpc::GrpcSource;
use rustman_core::domain::model::Auth;
use rustman_core::domain::request::ApiKeyLocation;
use rustman_core::domain::resolved::ResolvedRequest;

use crate::codegen::{Options, auth_header};
use crate::curl::shell_escape;

/// The command that makes the same call, one option per line. `grpcurl`
/// takes no scheme: a plain connection is an option.
pub(crate) fn export(request: &ResolvedRequest<'_>, options: Options) -> Result<String, String> {
    let grpc = request
        .grpc
        .as_ref()
        .ok_or("Only a gRPC request can be written as grpcurl.")?;
    match &request.auth {
        Auth::Digest { .. }
        | Auth::AwsSigV4 { .. }
        | Auth::ApiKey {
            location: ApiKeyLocation::Query,
            ..
        } => return Err("This auth can't be used with gRPC.".to_owned()),
        _ => {}
    }
    let (scheme, rest) = request
        .url
        .split_once("://")
        .unwrap_or(("http", &request.url));
    let is_encrypted = ["https", "grpcs"]
        .iter()
        .any(|known| scheme.eq_ignore_ascii_case(known));
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let has_port = host
        .rsplit_once(':')
        .is_some_and(|(_, port)| !port.is_empty() && !port.contains(']'));
    let port = if is_encrypted { 443 } else { 80 };
    let address = if has_port {
        host.to_owned()
    } else {
        format!("{host}:{port}")
    };

    let mut parts = Vec::new();
    if !is_encrypted {
        parts.push("-plaintext".to_owned());
    }
    if grpc.source == GrpcSource::Files {
        parts.extend(file_args(&grpc.files, &grpc.import_paths));
    }
    let auth = auth_header(&request.auth, options);
    let rows = request
        .headers
        .iter()
        .filter(|(name, _)| {
            auth.as_ref()
                .is_none_or(|(auth, _)| !auth.eq_ignore_ascii_case(name))
        })
        .chain(auth.iter().map(|(name, value)| (&**name, &**value)));
    parts.extend(rows.map(|(name, value)| {
        let row = format!("{name}: {value}");
        format!("-H {}", shell_escape(&row))
    }));
    let message = request.body.sent_text();
    if !message.trim().is_empty() {
        parts.push(format!("-d {}", shell_escape(&message)));
    }
    parts.push(shell_escape(&address));
    parts.push(shell_escape(&grpc.method));
    Ok(format!("grpcurl \\\n  {}", parts.join(" \\\n  ")))
}

/// `grpcurl` looks each file up in the import paths, so a file goes by its
/// name and its own folder becomes one of them.
fn file_args(files: &[String], import_paths: &[String]) -> Vec<String> {
    let split = |file: &str| {
        let at = file.rfind(['/', '\\']);
        at.map_or_else(
            || (".".to_owned(), file.to_owned()),
            |at| (file[..at].to_owned(), file[at + 1..].to_owned()),
        )
    };
    let mut folders = import_paths.to_vec();
    let mut names = Vec::new();
    for file in files {
        let (folder, name) = split(file);
        if !folders.contains(&folder) {
            folders.push(folder);
        }
        names.push(name);
    }
    let folders = folders
        .iter()
        .map(|folder| format!("-import-path {}", shell_escape(folder)));
    let names = names
        .iter()
        .map(|name| format!("-proto {}", shell_escape(name)));
    folders.chain(names).collect()
}

#[cfg(test)]
mod tests {
    use rustman_core::domain::collection::SavedRequest;
    use rustman_core::domain::protocol::Protocol;
    use rustman_core::domain::request::{AuthType, BodyType, KeyValue};

    use super::*;

    fn call(url: &str) -> SavedRequest {
        let mut request = SavedRequest::new_in(String::new(), "call".into());
        request.protocol = Protocol::Grpc;
        request.url = url.into();
        request.body_type = BodyType::Json;
        request.body = r#"{"id": "it's"}"#.into();
        request.protocol_options.grpc.method = "shop.v1.Shop/GetItem".into();
        request
    }

    fn exported(request: &SavedRequest) -> String {
        export(&request.resolve(None), Options::default()).unwrap()
    }

    #[test]
    fn a_call_becomes_a_command() {
        let mut request = call("localhost:50051");
        request.headers = vec![KeyValue {
            key: "x-tenant".into(),
            value: "blue".into(),
            ..KeyValue::new_empty()
        }];
        request.auth_type = AuthType::Bearer;
        request.bearer_token = "t0k".into();
        assert_eq!(
            exported(&request),
            r#"grpcurl \
  -plaintext \
  -H 'x-tenant: blue' \
  -H 'Authorization: Bearer t0k' \
  -d '{"id": "it'\''s"}' \
  localhost:50051 \
  shop.v1.Shop/GetItem"#
        );
    }

    #[test]
    fn an_encrypted_call_described_by_files_names_them() {
        let mut request = call("grpcs://api.test/ignored");
        request.body.clear();
        let grpc = &mut request.protocol_options.grpc;
        grpc.source = GrpcSource::Files;
        grpc.import_paths = vec!["/protos".into()];
        grpc.files = vec!["/protos/shop.proto".into(), r"C:\p\money.proto".into()];
        assert_eq!(
            exported(&request),
            r"grpcurl \
  -import-path /protos \
  -import-path 'C:\p' \
  -proto shop.proto \
  -proto money.proto \
  api.test:443 \
  shop.v1.Shop/GetItem"
        );
    }

    #[test]
    fn what_grpc_can_t_send_is_refused() {
        let mut request = call("h");
        request.auth_type = AuthType::Digest;
        let resolved = request.resolve(None);
        assert!(export(&resolved, Options::default()).is_err());
        request.protocol = Protocol::Http;
        let resolved = request.resolve(None);
        assert!(export(&resolved, Options::default()).is_err());
    }
}
