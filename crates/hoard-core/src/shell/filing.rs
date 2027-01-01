//! Filing into collections: what a filing sends, what it answers and how it is undone
//! (docs/design/core.md, "Collections").

use std::collections::HashSet;
use std::fmt;

use hoard_api::{
    CollectionId, CollectionItemsChange, ErrorCode, FileItems, GridOrder, ItemId, ItemsChanged,
    ItemsMove, PutItems, Refile, Selection, SelectionChange, TakeItems, UnfileItems,
};

use crate::api::{ApiClient, ClientError};
use crate::grid::{Selected, Step};
use crate::http::HttpError;
use crate::states::{ItemStates, Library, SelectionChanged, StateError};

/// Where a filing puts items, and takes them from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Filing {
    /// Into a regular collection, at its end.
    Add {
        into: i64,
    },
    /// Into one and out of another, as one change.
    Move {
        into: i64,
        out_of: i64,
    },
    Remove {
        out_of: i64,
    },
}

/// Why a filing, or its undo, was not made.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum FilingError {
    /// The core has no library to ask.
    NoLibrary,
    /// May pass: no connection, a time limit, a lost connection, a 5xx.
    NoAnswer { detail: String },
    /// A 403: the role may not edit items.
    NotAllowed,
    /// A 404: a collection named is no more.
    CollectionGone,
    /// Text that is no item's ID, for one item's filing.
    Gone,
    /// A selection of more IDs than a request can name. Nothing was sent.
    TooMany,
    /// `result_changed`: "everything" in a smart collection whose query is another now.
    ResultChanged,
    /// A 400: a collection that takes no filing, or the library refused it. For a reorder,
    /// not where an order can be changed, with nothing sent.
    Refused { detail: String },
    /// Anything else.
    Failed { detail: String },
}

impl fmt::Display for FilingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FilingError::NoLibrary => write!(f, "there is no library"),
            FilingError::NoAnswer { detail } => write!(f, "no answer: {detail}"),
            FilingError::NotAllowed => write!(f, "not allowed"),
            FilingError::CollectionGone => write!(f, "the collection is gone"),
            FilingError::Gone => write!(f, "the item is gone"),
            FilingError::TooMany => write!(f, "too many items are selected one by one"),
            FilingError::ResultChanged => write!(f, "the collection's query is another now"),
            FilingError::Refused { detail } => write!(f, "refused: {detail}"),
            FilingError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for FilingError {}

impl From<ClientError> for FilingError {
    fn from(error: ClientError) -> Self {
        let detail = error.to_string();
        match error {
            ClientError::Refused {
                code: ErrorCode::ResultChanged,
                ..
            } => FilingError::ResultChanged,
            ClientError::Refused { status: 403, .. } => FilingError::NotAllowed,
            ClientError::Refused { status: 404, .. } => FilingError::CollectionGone,
            ClientError::Refused { status: 400, .. } => FilingError::Refused { detail },
            ClientError::Refused { status, .. } if status >= 500 => {
                FilingError::NoAnswer { detail }
            }
            ClientError::NoAnswer { .. }
            | ClientError::Http(
                HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::ConnectionLost { .. },
            ) => FilingError::NoAnswer { detail },
            _ => FilingError::Failed { detail },
        }
    }
}

/// Why the selection could not be named, or its filing not sent.
impl From<StateError> for FilingError {
    fn from(error: StateError) -> Self {
        match error {
            StateError::NoLibrary => FilingError::NoLibrary,
            StateError::NotAllowed => FilingError::NotAllowed,
            StateError::Gone => FilingError::Gone,
            StateError::TooMany => FilingError::TooMany,
            StateError::ResultChanged => FilingError::ResultChanged,
            StateError::NoAnswer { detail } => FilingError::NoAnswer { detail },
            StateError::Failed { detail } => FilingError::Failed { detail },
            StateError::NotInTrash => FilingError::Failed {
                detail: error.to_string(),
            },
        }
    }
}

/// What a filing changed, with what it takes to reverse it.
#[derive(uniffi::Object)]
pub struct Filed {
    /// Where it was made, whichever library is active by the time it is undone.
    library: Library,
    client: ApiClient,
    count: u64,
    /// `None` where the library answered too much to be sent back.
    undo: Option<Refile>,
}

#[uniffi::export]
impl Filed {
    /// The items added, taken out or moved, without those renumbered to make room.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// False when the library changed more items than a request can name, and so answered
    /// nothing to reverse it by.
    pub fn can_undo(&self) -> bool {
        self.undo.is_some()
    }
}

impl Filed {
    pub(super) fn library(&self) -> (Library, ApiClient) {
        (self.library.clone(), self.client.clone())
    }

    pub(super) fn undo(&self) -> Option<&Refile> {
        self.undo.as_ref()
    }
}

/// The request that makes `filing` of the items `of`, which are added `before` an item, or
/// at the end; `order` is the grid they are added in the order of.
fn request(
    filing: Filing,
    before: Option<ItemId>,
    of: Selection,
    order: Option<GridOrder>,
) -> SelectionChange {
    let mut request = SelectionChange {
        of: Some(of),
        ..SelectionChange::default()
    };
    let into = |into, out_of: Option<i64>| {
        Some(FileItems {
            into: CollectionId(into),
            out_of: out_of.map(CollectionId),
            before,
            order,
        })
    };
    match filing {
        Filing::Add { into: to } => request.file = into(to, None),
        Filing::Move { into: to, out_of } => request.file = into(to, Some(out_of)),
        Filing::Remove { out_of } => {
            request.unfile = Some(UnfileItems {
                out_of: CollectionId(out_of),
            });
        }
    }
    request
}

/// What reverses `filing`, which did `done`; `None` where the library answered null. Where
/// it did so of the items renumbered alone, the order is put back and their positions are
/// not.
fn reverse(filing: Filing, done: ItemsChanged) -> Option<Refile> {
    if matches!(done.added, Some(None)) || matches!(done.taken, Some(None)) {
        return None;
    }
    let (into, out_of) = match filing {
        Filing::Add { into } => (Some(into), None),
        Filing::Move { into, out_of } => (Some(into), Some(out_of)),
        Filing::Remove { out_of } => (None, Some(out_of)),
    };
    let added = done.added.flatten().unwrap_or_default();
    let taken = done.taken.flatten().unwrap_or_default();
    let moved = done.moved.flatten().unwrap_or_default();
    let put = |collection: Option<i64>, was: Vec<_>| {
        (collection.filter(|_| !was.is_empty())).map(|collection| PutItems {
            collection: CollectionId(collection),
            was,
        })
    };
    Some(Refile {
        take: into.filter(|_| !added.is_empty()).map(|into| TakeItems {
            collection: CollectionId(into),
            items: added,
        }),
        put: [put(into, moved), put(out_of, taken)]
            .into_iter()
            .flatten()
            .collect(),
    })
}

/// Sends a change of the items of a selection, and tells the observers.
pub(super) async fn file(
    states: &ItemStates,
    library: Library,
    client: ApiClient,
    filing: Filing,
    before: Option<ItemId>,
    of: Selection,
    order: Option<GridOrder>,
) -> Result<Filed, FilingError> {
    let request = request(filing, before, of, order);
    let done = super::selection::change(states, &library, &client, request).await?;
    Ok(Filed {
        library,
        client,
        count: done.count,
        undo: reverse(filing, done),
    })
}

/// Files a selection of items made elsewhere into a collection, before one of its items or
/// at its end, in the order its own grid shows, and out of another.
pub(crate) async fn file_before(
    states: &ItemStates,
    library: Library,
    client: ApiClient,
    of: &Selected,
    into: i64,
    out_of: Option<i64>,
    before: Option<ItemId>,
) -> Result<Filed, FilingError> {
    let filing = match out_of {
        None => Filing::Add { into },
        Some(out_of) => Filing::Move { into, out_of },
    };
    let (selection, order) = (of.selection().await?, of.order());
    file(states, library, client, filing, before, selection, order).await
}

/// Where a reorder by hand puts items.
#[derive(Debug, Clone, Copy)]
pub(crate) enum MoveItems {
    /// Before an item, or at the end.
    Before(Option<ItemId>),
    Step(Step),
}

/// Moves items within a collection, side by side in the order they have there, and tells
/// the observers.
pub(crate) async fn reorder(
    states: &ItemStates,
    library: Library,
    client: ApiClient,
    collection: i64,
    items: Vec<ItemId>,
    to: MoveItems,
) -> Result<Filed, FilingError> {
    let named: HashSet<ItemId> = items.iter().copied().collect();
    let (before, to) = match to {
        MoveItems::Before(before) => (before, None),
        MoveItems::Step(step) => (None, Some(step.into())),
    };
    let change = CollectionItemsChange {
        move_items: Some(ItemsMove {
            items,
            before,
            keep: true,
            to,
        }),
        ..CollectionItemsChange::default()
    };
    let id = CollectionId(collection);
    let answer = client.change_collection_items(id, change).await;
    // Every position changed: those of items renumbered to make room are not counted, and
    // more than a request can name are answered as null.
    let moved = answer.as_ref().ok().map(|done| match &done.moved {
        Some(was) => (
            was.len(),
            was.iter().filter(|was| named.contains(&was.item)).count(),
        ),
        None => (named.len(), named.len()),
    });
    // One refused, lost or that moved nothing is nothing to the observers: the grid it was
    // made in learns how it ended by itself.
    if let Some((changed @ 1.., _)) = moved {
        let done = SelectionChanged {
            count: changed as u64,
            // No grid but the collection's own shows it.
            items: Some(HashSet::new()),
            collections: vec![collection],
        };
        states.selection_edited(&library, Some(&done));
    }
    let undo = answer?.moved.map(|was| Refile {
        put: (!was.is_empty())
            .then_some(PutItems {
                collection: id,
                was,
            })
            .into_iter()
            .collect(),
        take: None,
    });
    Ok(Filed {
        library,
        client,
        count: moved.map_or(0, |(_, count)| count as u64),
        undo,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use hoard_api::{ItemId, ItemPosition};

    use super::*;
    use crate::http::testing::MemoryHttpClient;
    use crate::libraries::HoardCore;
    use crate::secrets::MemorySecretStore;

    fn id(n: u8) -> ItemId {
        ItemId::new_v7(1, [n; 10])
    }

    fn refused(status: u16, code: ErrorCode) -> FilingError {
        ClientError::Refused {
            status,
            code,
            message: "no".into(),
            mistakes: Vec::new(),
            collection: None,
            tag: None,
        }
        .into()
    }

    #[test]
    fn a_failure_of_the_client_becomes_the_filings_error() {
        assert_eq!(
            refused(409, ErrorCode::ResultChanged),
            FilingError::ResultChanged
        );
        assert_eq!(refused(403, ErrorCode::Forbidden), FilingError::NotAllowed);
        assert_eq!(
            refused(404, ErrorCode::NotFound),
            FilingError::CollectionGone
        );
        assert!(matches!(
            refused(400, ErrorCode::InvalidRequest),
            FilingError::Refused { .. }
        ));
        for passing in [
            refused(500, ErrorCode::Internal),
            ClientError::Http(HttpError::Connect { detail: "x".into() }).into(),
            ClientError::Http(HttpError::Timeout { detail: "x".into() }).into(),
            ClientError::Http(HttpError::ConnectionLost { detail: "x".into() }).into(),
        ] {
            assert!(
                matches!(passing, FilingError::NoAnswer { .. }),
                "{passing:?}"
            );
        }
        for failed in [
            refused(401, ErrorCode::Unauthenticated),
            ClientError::Protocol { detail: "x".into() }.into(),
            ClientError::NotPaired.into(),
        ] {
            assert!(matches!(failed, FilingError::Failed { .. }), "{failed:?}");
        }
    }

    #[allow(clippy::type_complexity)]
    fn answered(
        count: u64,
        added: Option<Option<Vec<ItemId>>>,
        taken: Option<Option<Vec<ItemPosition>>>,
    ) -> ItemsChanged {
        ItemsChanged {
            count,
            changed: None,
            tag: None,
            was: None,
            added,
            taken,
            moved: None,
        }
    }

    fn was(n: u8) -> ItemPosition {
        ItemPosition {
            item: id(n),
            position: i64::from(n),
        }
    }

    fn take(collection: i64, n: u8) -> Option<TakeItems> {
        Some(TakeItems {
            collection: CollectionId(collection),
            items: vec![id(n)],
        })
    }

    fn put(collection: i64, n: u8) -> Vec<PutItems> {
        vec![PutItems {
            collection: CollectionId(collection),
            was: vec![was(n)],
        }]
    }

    #[test]
    fn a_filing_is_reversed_by_what_the_library_answered() {
        let moving = Filing::Move { into: 1, out_of: 2 };
        let done = answered(2, Some(Some(vec![id(1)])), Some(Some(vec![was(2)])));
        let refile = reverse(moving, done).unwrap();
        assert_eq!((refile.take, refile.put), (take(1, 1), put(2, 2)));

        let done = answered(1, Some(Some(vec![id(1)])), None);
        let refile = reverse(Filing::Add { into: 1 }, done).unwrap();
        assert_eq!((refile.take, refile.put), (take(1, 1), Vec::new()));

        let done = answered(1, None, Some(Some(vec![was(2)])));
        let refile = reverse(Filing::Remove { out_of: 2 }, done).unwrap();
        assert_eq!((refile.take, refile.put), (None, put(2, 2)));

        // What was renumbered to make room goes back too, unless the library named none.
        let renumbered = |moved| ItemsChanged {
            moved: Some(moved),
            ..answered(2, Some(Some(vec![id(1)])), Some(Some(vec![was(2)])))
        };
        let refile = reverse(moving, renumbered(Some(vec![was(3)]))).unwrap();
        let both = [put(1, 3), put(2, 2)].concat();
        assert_eq!((refile.take, refile.put), (take(1, 1), both));
        let refile = reverse(moving, renumbered(None)).unwrap();
        assert_eq!((refile.take, refile.put), (take(1, 1), put(2, 2)));

        // A part with no items is left out, and with neither it is of a count of 0.
        let done = answered(0, Some(Some(Vec::new())), Some(Some(Vec::new())));
        assert_eq!(reverse(moving, done), Some(Refile::default()));
    }

    #[test]
    fn a_filing_the_library_answered_null_of_has_no_undo() {
        for (filing, added, taken) in [
            (Filing::Add { into: 1 }, Some(None), None),
            (Filing::Remove { out_of: 2 }, None, Some(None)),
            (Filing::Move { into: 1, out_of: 2 }, Some(None), Some(None)),
        ] {
            let done = answered(200_000, added, taken);
            assert_eq!(reverse(filing, done), None, "{filing:?}");
        }
    }

    #[tokio::test]
    async fn the_undo_of_a_filing_that_cannot_be_undone_is_failed_and_sends_nothing() {
        let http = Arc::new(MemoryHttpClient::new());
        let filed = Filed {
            library: ("lib".into(), 1),
            // A request over it would go nowhere, and answer `NoAnswer`.
            client: ApiClient::local(http.clone()),
            count: 200_000,
            undo: None,
        };
        assert!(!filed.can_undo());
        let store = std::env::temp_dir().join(format!("hoard-core-filing-{}", std::process::id()));
        let dir = store.to_string_lossy().into_owned();
        // It is made off the runtime's threads, as the shell's own tests make it.
        let core = tokio::task::spawn_blocking(move || {
            HoardCore::new(http, Arc::new(MemorySecretStore::new()), dir, None, None).unwrap()
        })
        .await
        .unwrap();
        let undone = core.shell().undo_filing(Arc::new(filed)).await;
        assert!(
            matches!(undone, Err(FilingError::Failed { .. })),
            "{undone:?}"
        );
        drop(core);
        let _ = std::fs::remove_dir_all(store);
    }
}
