//! What a change over a selection, and an edit of one, give an app to say and to undo
//! (docs/design/core.md, "A selection").

use std::sync::Arc;

use hoard_api::{FieldRestore, ItemId, ItemsChanged, Selection, SelectionChange, Tag, TagId};

use crate::api::{ApiClient, ClientError};
use crate::grid::Selected;
use crate::states::{ItemStates, Library, SelectionChanged, StateChange};
use crate::upload_queue::TagToAdd;
use crate::viewer::{DetailsTag, EditError, SelectionEdit};

/// What a change over a selection changed.
#[derive(uniffi::Object)]
pub struct Changed {
    /// Where it was made, whichever library is active by the time it is undone.
    library: Library,
    client: ApiClient,
    change: StateChange,
    done: SelectionChanged,
}

impl Changed {
    pub(super) fn new(
        library: Library,
        client: ApiClient,
        change: StateChange,
        done: SelectionChanged,
    ) -> Changed {
        Changed {
            library,
            client,
            change,
            done,
        }
    }

    pub(super) fn library(&self) -> (Library, ApiClient) {
        (self.library.clone(), self.client.clone())
    }

    /// `None` when they are more than a request can name.
    pub(super) fn items(&self) -> Option<Vec<ItemId>> {
        let items = self.done.items.as_ref()?;
        Some(items.iter().copied().collect())
    }
}

#[uniffi::export]
impl Changed {
    pub fn count(&self) -> u64 {
        self.done.count
    }

    pub fn change(&self) -> StateChange {
        self.change
    }

    /// False when the library changed more items than a request can name, and so answered
    /// no list of them.
    pub fn can_undo(&self) -> bool {
        self.done.items.is_some()
    }
}

/// What an edit over a selection changed, with what it takes to reverse it.
#[derive(uniffi::Object)]
pub struct Edited {
    /// Where it was made, whichever library is active by the time it is undone.
    library: Library,
    client: ApiClient,
    count: u64,
    tag: Option<DetailsTag>,
    /// `None` where the library answered too much to be sent back.
    undo: Option<SelectionChange>,
}

#[uniffi::export]
impl Edited {
    /// How many items it changed: those that were not already as asked.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// The tag added or removed, as the library has it; `None` for a field.
    pub fn tag(&self) -> Option<DetailsTag> {
        self.tag.clone()
    }

    /// False when the library changed more than a request can name, and so answered nothing
    /// to reverse it by.
    pub fn can_undo(&self) -> bool {
        self.undo.is_some()
    }
}

impl Edited {
    pub(super) fn library(&self) -> (Library, ApiClient) {
        (self.library.clone(), self.client.clone())
    }

    pub(super) fn undo(&self) -> Option<&SelectionChange> {
        self.undo.as_ref()
    }
}

/// An edit of a selection, to be sent when its turn comes.
pub(super) struct Edit {
    states: Arc<ItemStates>,
    of: Arc<Selected>,
    edit: SelectionEdit,
    /// The request but for the selection; `None` for an edit of a custom field, which is
    /// checked against those there are when its turn comes.
    request: Option<SelectionChange>,
}

impl Edit {
    /// Checks the edit as far as that takes no read.
    pub(super) fn new(
        states: Arc<ItemStates>,
        of: Arc<Selected>,
        edit: SelectionEdit,
    ) -> Result<Edit, EditError> {
        let request = if edit.is_custom() {
            None
        } else {
            let request = edit.request(&[]);
            Some(request.map_err(|problem| EditError::NotValid { problem })?)
        };
        Ok(Edit {
            states,
            of,
            edit,
            request,
        })
    }

    pub(super) async fn send(self) -> Result<Edited, EditError> {
        let (library, client) = self.of.library();
        let mut request = match self.request {
            Some(request) => request,
            None => {
                let fields = client.fields().await?;
                let request = self.edit.request(&fields);
                request.map_err(|problem| EditError::NotValid { problem })?
            }
        };
        // The answer names no tag that was removed, and no tag's path. One there is is read
        // first, so that a read that fails is of an edit not made.
        let mut tag = match &self.edit {
            SelectionEdit::AddTag {
                tag: TagToAdd::Existing { id },
            }
            | SelectionEdit::RemoveTag { tag: id } => {
                let read = client.tag(TagId(*id)).await;
                Some(details(read.map_err(EditError::over_selection)?))
            }
            _ => None,
        };
        request.of = Some(self.of.selection().await?);
        let done = change(&self.states, &library, &client, request).await;
        let done = done.map_err(EditError::over_selection)?;
        if let Some(given) = &done.tag
            && tag.is_none()
        {
            let read = client.tag(given.id).await.map(details);
            // The edit is made: its tag is named at least.
            tag = Some(read.unwrap_or_else(|_| DetailsTag::new(given.id, &given.name, &[])));
        }
        Ok(Edited {
            library,
            client,
            count: done.count,
            tag,
            undo: opposite(&self.edit, done),
        })
    }
}

fn details(tag: Tag) -> DetailsTag {
    DetailsTag::new(tag.id, &tag.name, &tag.path)
}

/// The request that reverses `edit`, which did `done`.
fn opposite(edit: &SelectionEdit, done: ItemsChanged) -> Option<SelectionChange> {
    let mut undo = SelectionChange::default();
    match edit {
        SelectionEdit::AddTag { .. } => undo.remove_tag = Some(done.tag?.id),
        SelectionEdit::RemoveTag { tag } => {
            undo.add_tag = Some(hoard_api::TagChoice::Id(TagId(*tag)));
        }
        SelectionEdit::SetField { key, .. } | SelectionEdit::ClearField { key } => {
            let (key, was) = (key.clone(), done.was??);
            undo.restore = Some(FieldRestore { key, was });
            return Some(undo);
        }
    }
    undo.of = Some(Selection::Items(done.changed?));
    Some(undo)
}

/// Sends an edit or a filing over a selection, or the undo of one, and tells the observers.
pub(super) async fn change(
    states: &ItemStates,
    library: &Library,
    client: &ApiClient,
    request: SelectionChange,
) -> Result<ItemsChanged, ClientError> {
    let collections = named(&request);
    let answer = client.change_items(request).await;
    let done = answer.as_ref().ok().map(|done| SelectionChanged {
        collections,
        ..SelectionChanged::of(done)
    });
    states.selection_edited(library, done.as_ref());
    answer
}

/// The collections a filing, or the undo of one, names.
fn named(request: &SelectionChange) -> Vec<i64> {
    let file = request.file.iter();
    let file = file
        .flat_map(|file| [Some(file.into), file.out_of])
        .flatten();
    let unfile = request.unfile.iter().map(|unfile| unfile.out_of);
    let refile = request.refile.iter().flat_map(|refile| {
        let put = refile.put.iter().map(|put| put.collection);
        put.chain(refile.take.iter().map(|take| take.collection))
    });
    file.chain(unfile)
        .chain(refile)
        .map(|collection| collection.0)
        .collect()
}
