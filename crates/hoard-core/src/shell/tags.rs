//! A tag's commands, what a move answers and how it is undone
//! (docs/design/core.md, "Tags").

use std::fmt;
use std::sync::Arc;

use hoard_api::{
    ErrorCode, NewTag, SELECTION_IDS, TagChange, TagId, TagPlace, TagsDelete, TagsMerge, TagsMove,
};

use super::ShellModel;
use super::records::{MAX_NAME_CHARS, NameProblem};
use crate::api::{ApiClient, ClientError, TagRefusal};
use crate::grid::PathStep;
use crate::http::HttpError;
use crate::states::{Library, StateError};
use crate::viewer::{ValueProblem, check_tag_name};

/// A tag as the library has it now.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TagInfo {
    pub id: i64,
    pub name: String,
    pub aliases: Vec<String>,
    /// The tags above it, from the top level.
    pub path: Vec<PathStep>,
    /// Items carrying the tag itself, as this person sees them.
    pub own_items: u64,
    /// Whether any item at all carries it.
    pub in_use: bool,
    /// Tags directly inside it.
    pub children: u64,
}

/// The tag that has a refused name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TagHolder {
    pub tag: i64,
    pub name: String,
    /// The alias that has the name, when it is not the tag's name.
    pub alias: Option<String>,
    /// From the top level: an app offers no merge the library would refuse.
    pub path: Vec<PathStep>,
}

/// Why a command on a tag was not made.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum TagError {
    /// The core has no library to ask.
    NoLibrary,
    /// May pass: no connection, a time limit, a lost connection, a 5xx.
    NoAnswer { detail: String },
    /// A 403: the role may not manage tags.
    NotAllowed,
    /// A name too long is the library's refusal, the rest is found before anything is sent.
    InvalidName { problem: NameProblem },
    /// `refused` is the name or alias the library would not take, as it was sent.
    NameTaken { refused: String, by: TagHolder },
    /// A tag named is no more.
    Gone,
    /// A 400: under or into itself or a tag beneath it, or the library refused a name.
    Refused { detail: String },
    /// More tags than a request names; nothing was sent.
    TooMany,
    /// `items` as this person sees them; `more` when other items carry one.
    InUse {
        items: u64,
        more: bool,
        children: u64,
    },
    /// Anything else.
    Failed { detail: String },
}

impl fmt::Display for TagError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TagError::NoLibrary => write!(f, "there is no library"),
            TagError::NoAnswer { detail } => write!(f, "no answer: {detail}"),
            TagError::NotAllowed => write!(f, "not allowed"),
            TagError::InvalidName { problem } => write!(f, "invalid name: {problem:?}"),
            TagError::NameTaken { .. } => write!(f, "the name is taken"),
            TagError::Gone => write!(f, "the tag is gone"),
            TagError::Refused { detail } => write!(f, "refused: {detail}"),
            TagError::TooMany => write!(f, "too many tags"),
            TagError::InUse { .. } => write!(f, "the tags are in use"),
            TagError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for TagError {}

impl From<ClientError> for TagError {
    fn from(error: ClientError) -> Self {
        let detail = error.to_string();
        match error {
            ClientError::Refused {
                code: ErrorCode::NameTaken,
                tag: Some(tag),
                ..
            } => match *tag {
                TagRefusal::Taken { by, refused } => TagError::NameTaken {
                    refused,
                    by: TagHolder {
                        tag: by.id.0,
                        name: by.name,
                        alias: by.alias,
                        path: path(by.path),
                    },
                },
                TagRefusal::InUse(_) => TagError::Failed { detail },
            },
            ClientError::Refused {
                code: ErrorCode::TagsInUse,
                tag: Some(tag),
                ..
            } => match *tag {
                TagRefusal::InUse(used) => TagError::InUse {
                    items: used.items,
                    more: used.more,
                    children: used.children,
                },
                TagRefusal::Taken { .. } => TagError::Failed { detail },
            },
            ClientError::Refused { status: 403, .. } => TagError::NotAllowed,
            ClientError::Refused { status: 404, .. } => TagError::Gone,
            ClientError::Refused { status: 400, .. } => TagError::Refused { detail },
            ClientError::Refused { status, .. } if status >= 500 => TagError::NoAnswer { detail },
            ClientError::NoAnswer { .. }
            | ClientError::Http(
                HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::ConnectionLost { .. },
            ) => TagError::NoAnswer { detail },
            _ => TagError::Failed { detail },
        }
    }
}

/// Why a command was not sent.
impl From<StateError> for TagError {
    fn from(error: StateError) -> Self {
        match error {
            StateError::NoLibrary => TagError::NoLibrary,
            StateError::NotAllowed => TagError::NotAllowed,
            StateError::NoAnswer { detail } => TagError::NoAnswer { detail },
            other => TagError::Failed {
                detail: other.to_string(),
            },
        }
    }
}

fn path(steps: Vec<hoard_api::TagRef>) -> Vec<PathStep> {
    let steps = steps.into_iter().map(|step| PathStep {
        id: step.id.0,
        name: step.name,
    });
    steps.collect()
}

/// `text` trimmed, if it can be sent as a tag's name or other name.
fn checked(text: &str) -> Result<String, TagError> {
    check_tag_name(text).map_err(|problem| TagError::InvalidName {
        // The check answers these two alone.
        problem: match problem {
            ValueProblem::Empty => NameProblem::Empty,
            _ => NameProblem::ControlCharacter,
        },
    })
}

/// What a refused name or other name among `sent` answers: a 400 is for its length
/// when one is too long.
fn refused_name<'a>(error: ClientError, sent: impl IntoIterator<Item = &'a String>) -> TagError {
    let long = (sent.into_iter()).any(|name| name.chars().count() > MAX_NAME_CHARS);
    match error {
        ClientError::Refused { status: 400, .. } if long => TagError::InvalidName {
            problem: NameProblem::TooLong,
        },
        error => error.into(),
    }
}

/// The IDs of one request, which names no more than the library takes.
fn named(tags: Vec<i64>) -> Result<Vec<TagId>, TagError> {
    if tags.len() > SELECTION_IDS {
        return Err(TagError::TooMany);
    }
    Ok(tags.into_iter().map(TagId).collect())
}

/// The parent each moved tag had, to put it back.
#[derive(uniffi::Object)]
pub struct MovedTags {
    /// Where it was made, whichever library is active by the time it is undone.
    library: Library,
    client: ApiClient,
    /// Every tag whose parent the library changed.
    was: Vec<TagPlace>,
}

#[uniffi::export]
impl ShellModel {
    /// The tag `id`, read from the library.
    pub async fn tag(&self, id: i64) -> Result<TagInfo, TagError> {
        let (library, client) = self.library()?;
        self.in_turn(library, async move {
            let read = client.tag(TagId(id)).await?;
            Ok::<_, TagError>(TagInfo {
                id: read.id.0,
                name: read.name,
                aliases: read.aliases,
                path: path(read.path),
                own_items: read.own_item_count,
                in_use: read.in_use,
                children: read.child_count,
            })
        })
        .await
    }

    /// Makes a tag inside `parent`, or at the top level with `None`, and answers its ID.
    pub async fn make_tag(&self, name: String, parent: Option<i64>) -> Result<i64, TagError> {
        let name = checked(&name)?;
        let (library, client) = self.library()?;
        self.in_turn(library, async move {
            let parent = parent.map(TagId);
            let new = NewTag {
                name: name.clone(),
                parent,
            };
            match client.make_tag(new).await {
                Ok(made) => Ok(made.id.0),
                Err(error) => {
                    // The library refuses a parent that is no more as it does a name.
                    if let (ClientError::Refused { status: 400, .. }, Some(parent)) =
                        (&error, parent)
                        && let Err(ClientError::Refused { status: 404, .. }) =
                            client.tag(parent).await
                    {
                        return Err(TagError::Gone);
                    }
                    Err(refused_name(error, [&name]))
                }
            }
        })
        .await
    }

    /// Changes a tag's name and other names, together: all or none.
    pub async fn edit_tag(
        &self,
        id: i64,
        name: Option<String>,
        add_aliases: Vec<String>,
        remove_aliases: Vec<String>,
    ) -> Result<(), TagError> {
        let name = name.as_deref().map(checked).transpose()?;
        let add_aliases = (add_aliases.iter())
            .map(|alias| checked(alias))
            .collect::<Result<Vec<_>, _>>()?;
        let (library, client) = self.library()?;
        if name.is_none() && add_aliases.is_empty() && remove_aliases.is_empty() {
            return Ok(());
        }
        self.in_turn(library, async move {
            let change = TagChange {
                name: name.clone(),
                add_aliases: add_aliases.clone(),
                remove_aliases,
                ..TagChange::default()
            };
            match client.change_tag(TagId(id), change).await {
                Ok(_) => Ok(()),
                Err(error) => Err(refused_name(error, name.iter().chain(&add_aliases))),
            }
        })
        .await
    }

    /// Moves tags under `into`, or to the top level with `None`. All or none.
    pub async fn move_tags(
        &self,
        tags: Vec<i64>,
        into: Option<i64>,
    ) -> Result<Arc<MovedTags>, TagError> {
        let tags = named(tags)?;
        let (library, client) = self.library()?;
        let made = library.clone();
        self.in_turn(library, async move {
            let request = TagsMove {
                tags: Some(tags),
                parent: Some(into.map(TagId)),
                restore: None,
            };
            let moved = client.move_tags(request).await?;
            Ok::<_, TagError>(Arc::new(MovedTags {
                library: made,
                client,
                was: moved.was,
            }))
        })
        .await
    }

    /// Puts each tag `moved` changed back under the parent it had.
    pub async fn undo_move_tags(&self, moved: Arc<MovedTags>) -> Result<(), TagError> {
        if moved.was.is_empty() {
            return Ok(());
        }
        self.in_turn(moved.library.clone(), async move {
            let request = TagsMove {
                restore: Some(moved.was.clone()),
                ..TagsMove::default()
            };
            moved.client.move_tags(request).await?;
            Ok::<_, TagError>(())
        })
        .await
    }

    /// Merges tags into another, for good: its items and other names are then theirs too.
    pub async fn merge_tags(&self, tags: Vec<i64>, into: i64) -> Result<(), TagError> {
        let tags = named(tags)?;
        let (library, client) = self.library()?;
        self.in_turn(library, async move {
            let into = TagId(into);
            client.merge_tags(TagsMerge { tags, into }).await?;
            Ok::<_, TagError>(())
        })
        .await
    }

    /// Deletes tags; one that is no more is passed over. With `only_unused`, deletes
    /// nothing when any of them is carried by an item or holds a tag, and fails with
    /// [`TagError::InUse`].
    pub async fn delete_tags(&self, tags: Vec<i64>, only_unused: bool) -> Result<(), TagError> {
        let tags = named(tags)?;
        let (library, client) = self.library()?;
        self.in_turn(library, async move {
            let request = TagsDelete {
                tags,
                if_unused: only_unused,
            };
            client.delete_tags(request).await?;
            Ok::<_, TagError>(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_without_its_details_has_failed() {
        for code in [ErrorCode::NameTaken, ErrorCode::TagsInUse] {
            let refused = ClientError::Refused {
                status: 409,
                code,
                message: "m".into(),
                mistakes: Vec::new(),
                collection: None,
                tag: None,
            };
            let error = TagError::from(refused);
            assert!(matches!(error, TagError::Failed { .. }), "{error:?}");
        }
    }
}
