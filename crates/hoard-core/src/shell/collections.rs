//! A collection's commands, what a move answers and how it is undone
//! (docs/design/core.md, "Collections").

use std::fmt;
use std::sync::Arc;

use hoard_api::{
    CollectionChange, CollectionId, CollectionPlace, CollectionsDelete, CollectionsMove, ErrorCode,
};

use super::ShellModel;
use super::records::{MAX_NAME_CHARS, NameProblem, ShellCollectionKind, checked_name};
use crate::api::{ApiClient, ClientError};
use crate::grid::PathStep;
use crate::http::HttpError;
use crate::states::{Library, StateError, answer_of};

/// A collection as the library has it now.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CollectionInfo {
    pub id: i64,
    pub name: String,
    pub kind: ShellCollectionKind,
    /// The names above it, from the top level.
    pub path: Vec<PathStep>,
    /// How many collections are inside it, at every depth.
    pub collections_inside: u64,
}

/// Why a command on a collection was not made.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum CollectionError {
    /// The core has no library to ask.
    NoLibrary,
    /// May pass: no connection, a time limit, a lost connection, a 5xx.
    NoAnswer { detail: String },
    /// A 403: the role may not arrange collections.
    NotAllowed,
    /// A name too long is the library's refusal, the rest is found before anything is sent.
    InvalidName { problem: NameProblem },
    /// A sibling has the name, where the collection is or would be: `named` is that of the
    /// collection it was refused for, `None` where it could not be read.
    NameTaken { named: Option<String> },
    /// The collection, or the one it was to go into, is no more.
    Gone,
    /// A 400: into itself, into a collection inside it or into a smart one, or the library
    /// refused it. For a reorder, not where children can be reordered, with nothing sent.
    Refused { detail: String },
    /// Anything else.
    Failed { detail: String },
}

impl fmt::Display for CollectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CollectionError::NoLibrary => write!(f, "there is no library"),
            CollectionError::NoAnswer { detail } => write!(f, "no answer: {detail}"),
            CollectionError::NotAllowed => write!(f, "not allowed"),
            CollectionError::InvalidName { problem } => write!(f, "invalid name: {problem:?}"),
            CollectionError::NameTaken { .. } => write!(f, "the name is taken"),
            CollectionError::Gone => write!(f, "the collection is gone"),
            CollectionError::Refused { detail } => write!(f, "refused: {detail}"),
            CollectionError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for CollectionError {}

impl From<ClientError> for CollectionError {
    fn from(error: ClientError) -> Self {
        let detail = error.to_string();
        match error {
            ClientError::Refused {
                code: ErrorCode::NameTaken,
                ..
            } => CollectionError::NameTaken { named: None },
            ClientError::Refused { status: 403, .. } => CollectionError::NotAllowed,
            ClientError::Refused { status: 404, .. } => CollectionError::Gone,
            ClientError::Refused { status: 400, .. } => CollectionError::Refused { detail },
            ClientError::Refused { status, .. } if status >= 500 => {
                CollectionError::NoAnswer { detail }
            }
            ClientError::NoAnswer { .. }
            | ClientError::Http(
                HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::ConnectionLost { .. },
            ) => CollectionError::NoAnswer { detail },
            _ => CollectionError::Failed { detail },
        }
    }
}

/// Why a command was not sent.
impl From<StateError> for CollectionError {
    fn from(error: StateError) -> Self {
        match error {
            StateError::NoLibrary => CollectionError::NoLibrary,
            StateError::NotAllowed => CollectionError::NotAllowed,
            StateError::NoAnswer { detail } => CollectionError::NoAnswer { detail },
            other => CollectionError::Failed {
                detail: other.to_string(),
            },
        }
    }
}

/// Where each collection moved was, to put it back.
#[derive(uniffi::Object)]
pub struct Moved {
    /// Where it was made, whichever library is active by the time it is undone.
    library: Library,
    client: ApiClient,
    /// Every collection whose parent or position the library changed.
    was: Vec<CollectionPlace>,
}

impl Moved {
    pub(crate) fn new(library: Library, client: ApiClient, was: Vec<CollectionPlace>) -> Moved {
        Moved {
            library,
            client,
            was,
        }
    }
}

/// Sends a move of several collections, and answers where those it changed were. A refusal
/// for a name is given that of the collection it was refused for.
pub(crate) async fn move_many(
    client: &ApiClient,
    request: CollectionsMove,
) -> Result<Vec<CollectionPlace>, CollectionError> {
    match client.move_collections(request).await {
        Ok(moved) => Ok(moved.was),
        Err(ClientError::Refused {
            code: ErrorCode::NameTaken,
            collection,
            ..
        }) => {
            let named = match collection {
                Some(id) => client.collection(id).await.ok().map(|read| read.name),
                None => None,
            };
            Err(CollectionError::NameTaken { named })
        }
        Err(error) => Err(error.into()),
    }
}

impl ShellModel {
    /// Sends a command on the library, in its turn among the others.
    pub(super) async fn in_turn<T, E>(
        &self,
        library: Library,
        work: impl Future<Output = Result<T, E>> + Send + 'static,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<StateError> + Send + 'static,
    {
        let states = &self.inner.shared.states;
        answer_of(states.take_over(&self.inner.core, library, work)).await
    }
}

#[uniffi::export]
impl ShellModel {
    /// The collection `id`, read from the library, for the question before a deletion.
    pub async fn collection(&self, id: i64) -> Result<CollectionInfo, CollectionError> {
        let (library, client) = self.library()?;
        self.in_turn(library, async move {
            let read = client.collection(CollectionId(id)).await?;
            let path = read.path.into_iter().map(|step| PathStep {
                id: step.id.0,
                name: step.name,
            });
            Ok(CollectionInfo {
                id: read.id.0,
                name: read.name,
                kind: read.kind.into(),
                path: path.collect(),
                collections_inside: read.collection_count,
            })
        })
        .await
    }

    /// Gives a collection another name, checked as `make_collection` checks one.
    pub async fn rename_collection(&self, id: i64, name: String) -> Result<(), CollectionError> {
        let name =
            checked_name(&name).map_err(|problem| CollectionError::InvalidName { problem })?;
        let (library, client) = self.library()?;
        self.in_turn(library, async move {
            let long = name.chars().count() > MAX_NAME_CHARS;
            let change = CollectionChange {
                name: Some(name.clone()),
                ..CollectionChange::default()
            };
            match client.change_collection(CollectionId(id), change).await {
                Ok(_) => Ok(()),
                // Another 400 is not for its length: of a name of invisible characters
                // alone, which the library takes for none.
                Err(ClientError::Refused { status: 400, .. }) if long => {
                    Err(CollectionError::InvalidName {
                        problem: NameProblem::TooLong,
                    })
                }
                Err(error) => Err(match error.into() {
                    CollectionError::NameTaken { .. } => {
                        CollectionError::NameTaken { named: Some(name) }
                    }
                    other => other,
                }),
            }
        })
        .await
    }

    /// Moves collections, in the order given, into a regular collection, or to the top
    /// level with `None`: before the sibling `before`, or at the end. All or none.
    pub async fn move_collections(
        &self,
        collections: Vec<i64>,
        into: Option<i64>,
        before: Option<i64>,
    ) -> Result<Arc<Moved>, CollectionError> {
        let (library, client) = self.library()?;
        let made = library.clone();
        self.in_turn(library, async move {
            let request = CollectionsMove {
                collections: Some(collections.into_iter().map(CollectionId).collect()),
                parent: Some(into.map(CollectionId)),
                before: before.map(CollectionId),
                ..CollectionsMove::default()
            };
            let was = move_many(&client, request).await?;
            Ok(Arc::new(Moved::new(made, client, was)))
        })
        .await
    }

    /// Puts each collection `moved` changed back where it was.
    pub async fn undo_move(&self, moved: Arc<Moved>) -> Result<(), CollectionError> {
        if moved.was.is_empty() {
            return Ok(());
        }
        self.in_turn(moved.library.clone(), async move {
            let request = CollectionsMove {
                restore: Some(moved.was.clone()),
                ..CollectionsMove::default()
            };
            move_many(&moved.client, request).await?;
            Ok(())
        })
        .await
    }

    /// Deletes each collection with what is inside it; one that is no more is passed over.
    /// Their items stay.
    pub async fn delete_collections(&self, collections: Vec<i64>) -> Result<(), CollectionError> {
        let (library, client) = self.library()?;
        self.in_turn(library, async move {
            let collections = collections.into_iter().map(CollectionId).collect();
            let request = CollectionsDelete { collections };
            Ok(client.delete_collections(request).await?)
        })
        .await
    }
}
