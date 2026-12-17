//! What New Collection says and decides, without GTK: where the collection goes, the
//! line that says so, when Create is available and the reason for a refusal
//! (docs/design/gnome-screens.md, Making a collection).

use hoard_core::grid::PathStep;
use hoard_core::shell::{MakeCollectionError, NameProblem, Place, ShellCollectionKind};

use crate::adding;
use crate::strings;

/// Where the collection goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Where {
    Top,
    /// Inside the collection `id`; `path` holds the names from the top down to and
    /// including that collection, none while its own name is not read yet.
    Inside {
        id: i64,
        path: Vec<String>,
    },
}

impl Where {
    /// The collection to make it in, none at the top level.
    pub fn parent(&self) -> Option<i64> {
        match self {
            Where::Top => None,
            Where::Inside { id, .. } => Some(*id),
        }
    }
}

/// The line under the heading: "At the top level" or "In Reference › Anatomy".
pub fn where_line(at: &Where) -> String {
    match at {
        Where::Top => strings::new_collection_top().to_owned(),
        Where::Inside { path, .. } if path.is_empty() => {
            strings::new_collection_in_here().to_owned()
        }
        Where::Inside { path, .. } => strings::new_collection_in(&path.join(" › ")),
    }
}

/// Whether Create is available for the name typed.
pub fn can_create(name: &str) -> bool {
    !name.trim().is_empty()
}

/// Where a collection made from the place shown goes: inside the regular collection
/// shown (the one an add joins), at the top level anywhere else.
pub fn where_from(
    place: &Place,
    path: &[PathStep],
    name: Option<&str>,
    kind: Option<ShellCollectionKind>,
    search_everywhere: bool,
) -> Where {
    let joined = adding::joined_collections(place, kind, search_everywhere);
    let Some(id) = joined.first().copied() else {
        return Where::Top;
    };
    let path = match name {
        Some(name) => path
            .iter()
            .map(|step| step.name.clone())
            .chain([name.to_owned()])
            .collect(),
        // The names above without its own would read as another collection.
        None => Vec::new(),
    };
    Where::Inside { id, path }
}

/// The sentence for a refusal of the collection called `name`.
pub fn reason(error: &MakeCollectionError, name: &str) -> String {
    match error {
        MakeCollectionError::InvalidName { problem } => match problem {
            NameProblem::Empty => strings::collection_reason_empty(),
            NameProblem::TooLong => strings::collection_reason_too_long(),
            NameProblem::ControlCharacter => strings::collection_reason_control(),
            NameProblem::Slash => strings::collection_reason_slash(),
        }
        .to_owned(),
        MakeCollectionError::NameTaken => strings::collection_reason_taken(name.trim()),
        MakeCollectionError::ParentGone => strings::collection_reason_parent_gone().to_owned(),
        MakeCollectionError::NotAllowed => strings::collection_reason_not_allowed().to_owned(),
        MakeCollectionError::NoLibrary | MakeCollectionError::NoAnswer { .. } => {
            strings::add_reason_no_answer().to_owned()
        }
        MakeCollectionError::Failed { .. } => strings::add_reason_failed().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(path: &[&str]) -> Where {
        Where::Inside {
            id: 7,
            path: path.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    fn step(id: i64, name: &str) -> PathStep {
        PathStep {
            id,
            name: name.to_owned(),
        }
    }

    #[test]
    fn the_line_says_where_the_collection_goes() {
        assert_eq!(where_line(&Where::Top), "At the top level");
        assert_eq!(
            where_line(&inside(&["Reference", "Anatomy"])),
            "In Reference › Anatomy"
        );
        assert_eq!(where_line(&inside(&["Hands"])), "In Hands");
        assert_eq!(where_line(&inside(&[])), "In this collection");
    }

    #[test]
    fn create_needs_a_name_that_is_not_only_spaces() {
        assert!(!can_create(""));
        assert!(!can_create("  \t "));
        assert!(can_create("Hands"));
        assert!(can_create("  Hands "));
    }

    #[test]
    fn it_goes_inside_the_regular_collection_shown_and_at_the_top_elsewhere() {
        let regular = Some(ShellCollectionKind::Regular);
        let place = Place::Collection { id: 7 };
        let above = [step(2, "Reference")];
        let at = |place: &Place, name, kind, everywhere| {
            where_from(place, &above, name, kind, everywhere)
        };
        assert_eq!(
            at(&place, Some("Anatomy"), regular, false),
            inside(&["Reference", "Anatomy"])
        );
        // A search everywhere, a smart collection, one of unknown kind.
        assert_eq!(at(&place, Some("Anatomy"), regular, true), Where::Top);
        assert_eq!(
            at(
                &place,
                Some("Anatomy"),
                Some(ShellCollectionKind::Smart),
                false
            ),
            Where::Top
        );
        assert_eq!(at(&place, Some("Anatomy"), None, false), Where::Top);
        assert_eq!(at(&Place::All, None, regular, false), Where::Top);
        // Its own name not read: the names above would read as another collection.
        assert_eq!(at(&place, None, regular, false), inside(&[]));
        assert_eq!(
            at(&place, Some("Anatomy"), regular, false).parent(),
            Some(7)
        );
        assert_eq!(Where::Top.parent(), None);
    }

    #[test]
    fn each_refusal_has_its_sentence() {
        let invalid = |problem| MakeCollectionError::InvalidName { problem };
        let detail = || "x".to_owned();
        for (error, sentence) in [
            (invalid(NameProblem::Empty), "Give the collection a name"),
            (invalid(NameProblem::TooLong), "The name is too long"),
            (
                invalid(NameProblem::ControlCharacter),
                "The name has a character that can't be used",
            ),
            (invalid(NameProblem::Slash), "A name can't contain a slash"),
            (
                MakeCollectionError::NameTaken,
                "There is already a collection called “Hands” here",
            ),
            (
                MakeCollectionError::ParentGone,
                "The collection it was to go in is no longer in the library",
            ),
            (
                MakeCollectionError::NotAllowed,
                "This library does not let you make collections",
            ),
            (MakeCollectionError::NoLibrary, "The library did not answer"),
            (
                MakeCollectionError::NoAnswer { detail: detail() },
                "The library did not answer",
            ),
            (
                MakeCollectionError::Failed { detail: detail() },
                "Something went wrong in the library",
            ),
        ] {
            assert_eq!(reason(&error, " Hands "), sentence);
        }
    }
}
