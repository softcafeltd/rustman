//! The services a server offers, read from `.proto` files or put together
//! from what reflection returned.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use prost_reflect::prost_types::FileDescriptorProto;
use prost_reflect::{DescriptorPool, MethodDescriptor};
use protox::Compiler;

use super::{GrpcMethod, template};

const REFLECTION: &str = "grpc.reflection.";

#[derive(Debug, Clone)]
pub(super) struct Schema {
    pub(super) pool: DescriptorPool,
    /// The files it was read from and when each last changed.
    read_from: Vec<(PathBuf, Option<SystemTime>)>,
}

impl Schema {
    /// Puts together the files a server described itself with.
    pub(super) fn of_server(files: Vec<FileDescriptorProto>) -> Result<Self, String> {
        // `prost-reflect` panics on a syntax it doesn't know.
        let unknown = files
            .iter()
            .find(|file| !matches!(file.syntax.as_deref(), None | Some("proto2" | "proto3")));
        if let Some(file) = unknown {
            return Err(format!(
                "{} is written in {}. Only proto2 and proto3 are supported.",
                file.name(),
                match file.syntax() {
                    "editions" => "a protobuf edition",
                    syntax => syntax,
                }
            ));
        }
        let mut pool = DescriptorPool::new();
        pool.add_file_descriptor_protos(files)
            .map_err(|e| format!("The server's description is invalid: {e}"))?;
        Ok(Self {
            pool,
            read_from: Vec::new(),
        })
    }

    pub(super) fn read(files: &[String], import_paths: &[String]) -> Result<Self, String> {
        if files.is_empty() {
            return Err("Add the .proto file that describes the service.".to_owned());
        }
        let own_folders = files.iter().filter_map(|file| Path::new(file).parent());
        let folders = import_paths.iter().map(Path::new).chain(own_folders);
        let mut compiler = Compiler::new(folders).map_err(|e| e.to_string())?;
        for file in files {
            compiler
                .open_file(file)
                .map_err(|e| format!("Can't read {file}: {e}"))?;
        }
        let read_from = compiler
            .files()
            .filter_map(|file| file.path())
            .map(|path| (path.to_owned(), changed_at(path)))
            .collect();
        Ok(Self {
            pool: compiler.descriptor_pool(),
            read_from,
        })
    }

    /// Whether none of its files changed since it was read.
    pub(super) fn is_fresh(&self) -> bool {
        self.read_from
            .iter()
            .all(|(path, changed)| changed_at(path) == *changed)
    }

    fn all(&self) -> impl Iterator<Item = MethodDescriptor> + '_ {
        self.pool
            .services()
            .filter(|service| !service.full_name().starts_with(REFLECTION))
            .flat_map(|service| service.methods().collect::<Vec<_>>())
    }

    pub(super) fn methods(&self) -> Vec<GrpcMethod> {
        self.all()
            .map(|method| GrpcMethod {
                path: path_of(&method),
                is_client_streaming: method.is_client_streaming(),
                is_server_streaming: method.is_server_streaming(),
                template: template::of(&method.input()),
            })
            .collect()
    }

    pub(super) fn method(&self, path: &str) -> Result<MethodDescriptor, String> {
        let path = path.trim().trim_start_matches('/');
        if path.is_empty() {
            return Err("Choose the method to call.".to_owned());
        }
        self.all()
            .find(|method| path_of(method) == path)
            .ok_or_else(|| format!("{path} isn't a method the service description knows."))
    }
}

pub(super) fn path_of(method: &MethodDescriptor) -> String {
    format!("{}/{}", method.parent_service().full_name(), method.name())
}

fn changed_at(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|file| file.modified()).ok()
}

#[cfg(test)]
mod tests {
    use prost::Message as _;
    use prost_reflect::DynamicMessage;
    use prost_reflect::prost_types::FileDescriptorSet;

    use super::super::details;
    use super::*;

    fn shop() -> Schema {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../rustman-testkit/fixtures/grpc/shop.proto"
        );
        Schema::read(&[file.to_owned()], &[]).unwrap()
    }

    fn cases() -> u64 {
        std::env::var("RUSTMAN_FUZZ_CASES")
            .ok()
            .and_then(|cases| cases.parse().ok())
            .unwrap_or(3_000)
    }

    /// `bytes` with a few of them changed, dropped or repeated.
    fn damaged(bytes: &[u8], random: &mut impl FnMut() -> usize) -> Vec<u8> {
        let mut out = bytes.to_vec();
        for _ in 0..=random() % 4 {
            if out.is_empty() {
                break;
            }
            let at = random() % out.len();
            match random() % 4 {
                0 => out.truncate(at),
                1 => {
                    out.remove(at);
                }
                2 => out.insert(at, out[at]),
                _ => out[at] = u8::try_from(random() % 256).unwrap_or_default(),
            }
        }
        out
    }

    fn generator() -> impl FnMut() -> usize {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            usize::try_from(seed >> 33).unwrap_or_default()
        }
    }

    /// Descriptions and replies come from a server; a library that panics on
    /// them would end the app.
    #[test]
    fn damaged_descriptions_and_replies_never_panic() {
        let schema = shop();
        let item = schema.pool.get_message_by_name("shop.v1.Item").unwrap();
        let set = FileDescriptorSet {
            file: schema.pool.file_descriptor_protos().cloned().collect(),
        };
        let mut json = serde_json::Deserializer::from_str(
            r#"{"id": "a", "price": {"currency": "USD", "units": "5"}, "tags": ["x", "y"]}"#,
        );
        let reply = DynamicMessage::deserialize(item.clone(), &mut json).unwrap();
        let (set, reply) = (set.encode_to_vec(), reply.encode_to_vec());
        let mut random = generator();
        let mut described = 0;
        for _ in 0..cases() {
            if let Ok(set) = FileDescriptorSet::decode(damaged(&set, &mut random).as_slice()) {
                described += Schema::of_server(set.file).map_or(0, |schema| schema.methods().len());
            }
            let reply = damaged(&reply, &mut random);
            if let Ok(message) = DynamicMessage::decode(item.clone(), reply.as_slice()) {
                let _ = details::to_json(&message);
            }
        }
        assert!(described > 0);
    }

    #[test]
    fn a_file_in_an_edition_is_refused() {
        let file = FileDescriptorProto {
            name: Some("new.proto".to_owned()),
            syntax: Some("editions".to_owned()),
            ..FileDescriptorProto::default()
        };
        let error = Schema::of_server(vec![file]).unwrap_err();
        assert!(error.starts_with("new.proto is written in a protobuf edition"));
    }

    #[test]
    fn deeply_nested_files_are_an_error_not_a_stack_overflow() {
        let folder = std::env::temp_dir().join(format!("rustman-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&folder).unwrap();
        for depth in [10, 100_000] {
            let file = folder.join(format!("deep{depth}.proto"));
            let nested = "message A {".repeat(depth) + &"}".repeat(depth);
            fs::write(&file, format!("syntax = \"proto3\";\n{nested}")).unwrap();
            let read = Schema::read(&[file.display().to_string()], &[]);
            assert_eq!(read.is_ok(), depth == 10);
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
