//! What a change over a selection gives an app to say and to undo
//! (docs/design/core.md, "A selection").

use hoard_api::ItemId;

use crate::api::ApiClient;
use crate::states::{Library, SelectionChanged, StateChange};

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
