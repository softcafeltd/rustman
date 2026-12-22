//! Asks a server which services it offers. `v1` and `v1alpha` of the
//! protocol differ only in their name.

use std::collections::{HashMap, HashSet, VecDeque};

use prost::Message as _;
use prost_reflect::DescriptorPool;
use prost_reflect::prost_types::FileDescriptorProto;
use tokio::sync::mpsc;
use tonic::metadata::MetadataMap;
use tonic::transport::Channel;
use tonic::{Code, Status, Streaming};

use super::client::{self, Bytes};
use super::schema::Schema;

const VERSIONS: [&str; 2] = [
    "/grpc.reflection.v1.ServerReflection/ServerReflectionInfo",
    "/grpc.reflection.v1alpha.ServerReflection/ServerReflectionInfo",
];
/// More files than this are not a service description.
const MAX_FILES: usize = 5_000;
const WELL_KNOWN: &str = "google/protobuf/";

#[derive(Clone, PartialEq, prost::Message)]
struct Question {
    #[prost(string, tag = "1")]
    host: String,
    #[prost(oneof = "Ask", tags = "3, 4, 7")]
    ask: Option<Ask>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
enum Ask {
    #[prost(string, tag = "3")]
    FileByName(String),
    #[prost(string, tag = "4")]
    FileContaining(String),
    #[prost(string, tag = "7")]
    Services(String),
}

#[derive(Clone, PartialEq, prost::Message)]
struct Answer {
    #[prost(oneof = "Told", tags = "4, 6, 7")]
    told: Option<Told>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
enum Told {
    #[prost(message, tag = "4")]
    Files(Files),
    #[prost(message, tag = "6")]
    Services(Services),
    #[prost(message, tag = "7")]
    Refused(Refused),
}

#[derive(Clone, PartialEq, prost::Message)]
struct Files {
    #[prost(bytes = "vec", repeated, tag = "1")]
    files: Vec<Vec<u8>>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct Services {
    #[prost(message, repeated, tag = "1")]
    services: Vec<Service>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct Service {
    #[prost(string, tag = "1")]
    name: String,
}

#[derive(Clone, PartialEq, prost::Message)]
struct Refused {
    #[prost(int32, tag = "1")]
    code: i32,
    #[prost(string, tag = "2")]
    message: String,
}

pub(super) async fn describe(channel: &Channel, metadata: &MetadataMap) -> Result<Schema, String> {
    let mut last = None;
    for version in VERSIONS {
        match ask_version(channel, metadata, version).await {
            Err(Failure::Status(status)) if status.code() == Code::Unimplemented => {
                last = Some(status);
            }
            Err(Failure::Status(status)) => {
                return Err(format!(
                    "The server didn't describe its services: {}",
                    client::explain(&status)
                ));
            }
            Err(Failure::Told(reason)) => return Err(reason),
            Ok(schema) => return Ok(schema),
        }
    }
    debug_assert!(last.is_some());
    Err("The server has no reflection. Use its .proto files instead.".to_owned())
}

enum Failure {
    Status(Status),
    Told(String),
}

impl From<Status> for Failure {
    fn from(status: Status) -> Self {
        Self::Status(status)
    }
}

/// One conversation: a question is sent once the last one was answered.
struct Conversation {
    questions: mpsc::Sender<Bytes>,
    answers: Streaming<Bytes>,
}

impl Conversation {
    async fn ask(&mut self, ask: Ask) -> Result<Told, Failure> {
        let question = Question {
            host: String::new(),
            ask: Some(ask),
        };
        // A closed channel shows as the end of the answers.
        let _ = self.questions.send(question.encode_to_vec()).await;
        let ended = || Failure::Told("The server stopped describing its services.".to_owned());
        let answer = self.answers.message().await?.ok_or_else(ended)?;
        Answer::decode(answer.as_slice())
            .ok()
            .and_then(|answer| answer.told)
            .ok_or_else(|| {
                Failure::Told("The server's reflection answer is unreadable.".to_owned())
            })
    }

    /// The files of an answer; none when the server refused.
    async fn files(&mut self, ask: Ask) -> Result<Vec<FileDescriptorProto>, Failure> {
        match self.ask(ask).await? {
            Told::Files(found) => found
                .files
                .iter()
                .map(|file| FileDescriptorProto::decode(file.as_slice()))
                .collect::<Result<_, _>>()
                .map_err(|e| Failure::Told(format!("The server sent an unreadable file: {e}"))),
            Told::Services(_) | Told::Refused(_) => Ok(Vec::new()),
        }
    }
}

async fn ask_version(
    channel: &Channel,
    metadata: &MetadataMap,
    version: &'static str,
) -> Result<Schema, Failure> {
    let (questions, asked) = mpsc::channel(1);
    // The server may hold back its headers until the first question.
    let first = Question {
        host: String::new(),
        ask: Some(Ask::Services(String::new())),
    };
    let _ = questions.send(first.encode_to_vec()).await;
    let answers = client::open(channel, metadata, version, asked, None, usize::MAX)
        .await?
        .into_inner();
    let mut conversation = Conversation { questions, answers };
    let Some(first) = conversation.answers.message().await? else {
        return Err(Failure::Told("The server described nothing.".to_owned()));
    };
    let services = match Answer::decode(first.as_slice()).map(|answer| answer.told) {
        Ok(Some(Told::Services(told))) => told.services,
        Ok(Some(Told::Refused(refused))) => {
            return Err(Failure::Told(format!(
                "The server didn't list its services: {}",
                refused.message
            )));
        }
        _ => {
            return Err(Failure::Told(
                "The server's reflection answer is unreadable.".to_owned(),
            ));
        }
    };

    let mut files: HashMap<String, FileDescriptorProto> = HashMap::new();
    let mut wanted = VecDeque::new();
    for service in services {
        let found = conversation
            .files(Ask::FileContaining(service.name))
            .await?;
        keep(found, &mut files, &mut wanted);
    }
    let mut asked = HashSet::new();
    while let Some(name) = wanted.pop_front() {
        if files.contains_key(&name) || !asked.insert(name.clone()) {
            continue;
        }
        if files.len() + wanted.len() > MAX_FILES {
            return Err(Failure::Told(format!(
                "The server's description has more than {MAX_FILES} files."
            )));
        }
        let mut found = conversation.files(Ask::FileByName(name.clone())).await?;
        if found.is_empty() && name.starts_with(WELL_KNOWN) {
            found.extend(
                DescriptorPool::global()
                    .get_file_by_name(&name)
                    .map(|file| file.file_descriptor_proto().clone()),
            );
        }
        if found.is_empty() {
            return Err(Failure::Told(format!(
                "The server doesn't describe {name}, which its services need."
            )));
        }
        keep(found, &mut files, &mut wanted);
    }
    Schema::of_server(files.into_values().collect()).map_err(Failure::Told)
}

fn keep(
    found: Vec<FileDescriptorProto>,
    files: &mut HashMap<String, FileDescriptorProto>,
    wanted: &mut VecDeque<String>,
) {
    for file in found {
        wanted.extend(file.dependency.iter().cloned());
        files.insert(file.name().to_owned(), file);
    }
}
