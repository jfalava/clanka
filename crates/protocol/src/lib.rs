//! What `clanka rpc` and the clanka app say to each other: JSON-RPC 2.0, one
//! message per line, over the child's stdin and stdout (or an SSH session's).
//! The app sends requests and `$/cancelRequest`; `clanka rpc` answers each
//! request once and may send `$/progress` about it before.
//!
//! Each method is a type implementing [`Method`], which names it and says what
//! it takes and answers. The first request on a connection is [`Hello`]: the
//! app compares its [`PROTOCOL`] with the one `clanka rpc` speaks and stops
//! when they differ.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

pub mod model;

use model::{
    Deletion, Detail, Ended, FactIssue, Found, Frozen, Listed, Memory, Overview, Reread, Rollback,
    RollbackPlan, WriteEntry,
};

/// The version of these messages. Both ends must speak the same one: any
/// change to a method, its parameters or its answer raises it.
pub const PROTOCOL: u32 = 1;

/// A request's ID, as JSON-RPC allows: a number or a string. The app uses numbers.
pub type Id = Value;

/// The progress notification: [`Progress`] about a request still running.
pub const PROGRESS: &str = "$/progress";
/// The cancel notification: [`Cancel`] a request still running.
pub const CANCEL: &str = "$/cancelRequest";

/// A method: its name on the wire, what it takes and what it answers.
pub trait Method {
    const NAME: &'static str;
    type Params: Serialize + DeserializeOwned;
    type Result: Serialize + DeserializeOwned;
}

macro_rules! methods {
    ($($(#[$meta:meta])* $name:ident = $wire:literal ($params:ty) -> $result:ty;)+) => {
        $(
            $(#[$meta])*
            pub struct $name;
            impl Method for $name {
                const NAME: &'static str = $wire;
                type Params = $params;
                type Result = $result;
            }
        )+
        /// Every method's name, in the order they are declared.
        pub const METHODS: &[&str] = &[$($wire),+];
    };
}

methods! {
    /// Which protocol and which clanka answer. The first request on a connection.
    Hello = "hello" (Empty) -> Greeting;
    /// Every companion set up on the machine (`clanka list`). Opens no database.
    List = "list" (Empty) -> Vec<Listed>;
    /// A companion's state, mood, note and soul sections.
    GetOverview = "overview" (Companion) -> Overview;
    /// Every memory, replaced ones included, oldest first (`clanka memories`).
    Memories = "memories" (Companion) -> Vec<Memory>;
    /// One memory's history and the turns it was written from.
    GetDetail = "memory" (MemoryOf) -> Detail;
    /// What a query brings up, without marking anything recalled (`clanka recall`).
    Recall = "recall" (Query) -> Found;
    /// Every write at or after `since` (`clanka doctor log`).
    Log = "doctor.log" (Since) -> Vec<WriteEntry>;
    /// Memories with facts never said (`clanka doctor check-facts`).
    CheckFacts = "doctor.check_facts" (Companion) -> Vec<FactIssue>;
    /// `clanka doctor freeze`.
    Freeze = "doctor.freeze" (Companion) -> Frozen;
    /// `clanka doctor unfreeze`.
    Unfreeze = "doctor.unfreeze" (Companion) -> Frozen;
    /// `clanka doctor end-session`: drops an open dream, else ends the open conversation.
    EndSession = "doctor.end_session" (Companion) -> Ended;
    /// What deleting these memories would also remove; changes nothing.
    DeletePlan = "doctor.delete_plan" (MemoriesOf) -> Deletion;
    /// `clanka doctor delete`: all of them, or none when one is not there.
    Delete = "doctor.delete" (MemoriesOf) -> Deletion;
    /// What rolling back to `to` would undo; changes nothing.
    PlanRollback = "doctor.rollback_plan" (RollbackTo) -> RollbackPlan;
    /// `clanka doctor rollback`, refused when the memory was written to after `seen`.
    DoRollback = "doctor.rollback" (RollbackOrder) -> Rollback;
    /// `clanka doctor reinterpret`, on the companion's model.
    Reinterpret = "doctor.reinterpret" (MemoriesOf) -> Reread;
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Empty {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Greeting {
    pub protocol: u32,
    /// The clanka version that answers.
    pub clanka: String,
    pub os: String,
    pub arch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Companion {
    pub companion: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryOf {
    pub companion: Uuid,
    pub memory: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoriesOf {
    pub companion: Uuid,
    pub ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Query {
    pub companion: Uuid,
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Since {
    pub companion: Uuid,
    /// Writes at or after this time; every write when `None`.
    pub since: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackTo {
    pub companion: Uuid,
    /// Writes at or after this time are undone.
    pub to: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackOrder {
    pub companion: Uuid,
    pub to: i64,
    /// The `seen` of the plan this rollback was shown.
    pub seen: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    /// The request it is about.
    pub id: Id,
    /// What it is doing now, as a person reads it.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cancel {
    pub id: Id,
}

/// Why a request was not answered with a result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub const PARSE: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const NO_METHOD: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL: i64 = -32603;
    /// Cancelled before it changed anything (LSP's code).
    pub const CANCELLED: i64 = -32800;
    /// No such companion or memory.
    pub const NOT_FOUND: i64 = -32001;
    /// The core will not do it as things stand: not frozen, seared, archived.
    pub const REFUSED: i64 = -32002;

    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RpcError {}

/// One line on the wire, read.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Request {
        id: Id,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: Id,
        outcome: Result<Value, RpcError>,
    },
}

impl Message {
    /// Reads one line. A line that is no JSON-RPC 2.0 message is an error to
    /// answer with, with the request's ID when it has one.
    pub fn decode(line: &str) -> Result<Self, (Option<Id>, RpcError)> {
        let value: Value = serde_json::from_str(line)
            .map_err(|e| (None, RpcError::new(RpcError::PARSE, e.to_string())))?;
        let id = value.get("id").cloned();
        let invalid = |why: &str| (id.clone(), RpcError::new(RpcError::INVALID_REQUEST, why));
        if value.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Err(invalid("not JSON-RPC 2.0"));
        }
        let params = value.get("params").cloned().unwrap_or(json!({}));
        match (value.get("method"), id.clone()) {
            (Some(Value::String(method)), Some(id)) => Ok(Message::Request {
                id,
                method: method.clone(),
                params,
            }),
            (Some(Value::String(method)), None) => Ok(Message::Notification {
                method: method.clone(),
                params,
            }),
            (Some(_), _) => Err(invalid("the method is not a string")),
            (None, Some(id)) => {
                let outcome = match (value.get("result"), value.get("error")) {
                    (Some(result), None) => Ok(result.clone()),
                    (None, Some(error)) => Err(serde_json::from_value(error.clone())
                        .map_err(|_| invalid("an error without a code and a message"))?),
                    _ => return Err(invalid("a response needs a result or an error")),
                };
                Ok(Message::Response { id, outcome })
            }
            (None, None) => Err(invalid("neither a request nor a response")),
        }
    }

    /// The message as one line, without its newline.
    pub fn encode(&self) -> String {
        let value = match self {
            Message::Request { id, method, params } => {
                json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
            }
            Message::Notification { method, params } => {
                json!({ "jsonrpc": "2.0", "method": method, "params": params })
            }
            Message::Response {
                id,
                outcome: Ok(result),
            } => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Message::Response {
                id,
                outcome: Err(error),
            } => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
        };
        value.to_string()
    }

    /// A request for `M`.
    pub fn request<M: Method>(id: u64, params: &M::Params) -> Self {
        Message::Request {
            id: id.into(),
            method: M::NAME.into(),
            params: serde_json::to_value(params).expect("params serialize"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_reads_back_as_the_message_it_was() {
        let companion = Uuid::nil();
        let messages = [
            Message::request::<Freeze>(7, &Companion { companion }),
            Message::Notification {
                method: PROGRESS.into(),
                params: json!({ "id": 7, "message": "Opening Nova" }),
            },
            Message::Response {
                id: json!(7),
                outcome: Ok(json!({ "frozen": true })),
            },
            Message::Response {
                id: json!("a"),
                outcome: Err(RpcError::new(RpcError::REFUSED, "not frozen")),
            },
        ];
        for message in messages {
            assert_eq!(Message::decode(&message.encode()), Ok(message.clone()));
        }
    }

    #[test]
    fn what_is_not_a_message_is_an_error_with_the_id_it_had() {
        let (id, error) = Message::decode("{").unwrap_err();
        assert_eq!((id, error.code), (None, RpcError::PARSE));
        let (id, error) = Message::decode(r#"{"id":3,"method":"list"}"#).unwrap_err();
        assert_eq!(
            (id, error.code),
            (Some(json!(3)), RpcError::INVALID_REQUEST)
        );
        let (_, error) = Message::decode(r#"{"jsonrpc":"2.0","id":3}"#).unwrap_err();
        assert_eq!(error.code, RpcError::INVALID_REQUEST);
    }
}
