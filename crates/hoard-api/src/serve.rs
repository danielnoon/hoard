//! What `hoard-server serve` tells the app that supervises it (docs/design/server.md):
//! why it could not start, by its exit status, and that it is upgrading its database, by
//! two lines of its log. Not part of the HTTP API.

/// The log's line as `serve` begins to upgrade a database that holds a library.
pub const UPGRADE_BEGINS: &str = "upgrading the library's database";

/// The log's line once that upgrade has succeeded.
pub const UPGRADE_ENDS: &str = "the library's database is upgraded";

/// What a line of `serve`'s log says about an upgrade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Upgrade {
    Begins,
    Ends,
}

impl Upgrade {
    /// What `line` says, by how it ends: a line of the log begins with its time and level.
    pub fn of_line(line: &str) -> Option<Upgrade> {
        if line.ends_with(UPGRADE_BEGINS) {
            Some(Upgrade::Begins)
        } else if line.ends_with(UPGRADE_ENDS) {
            Some(Upgrade::Ends)
        } else {
            None
        }
    }
}

/// A reason `hoard-server serve` could not start that has an exit status of its own.
/// Any other failure to start exits with status 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServeFailure {
    /// Another server holds the library.
    InUse,
    /// The library's directory cannot be created or written.
    NotWritable,
    /// The library's database was written by a newer Hoard.
    NewerLibrary,
}

impl ServeFailure {
    /// The exit status `serve` ends with for this reason.
    pub fn code(self) -> u8 {
        match self {
            ServeFailure::InUse => 3,
            ServeFailure::NotWritable => 4,
            ServeFailure::NewerLibrary => 5,
        }
    }

    /// The reason an exit status names, if it names one.
    pub fn from_code(code: i32) -> Option<ServeFailure> {
        [
            ServeFailure::InUse,
            ServeFailure::NotWritable,
            ServeFailure::NewerLibrary,
        ]
        .into_iter()
        .find(|failure| i32::from(failure.code()) == code)
    }
}

#[cfg(test)]
mod tests {
    use super::{ServeFailure, UPGRADE_BEGINS, UPGRADE_ENDS, Upgrade};

    #[test]
    fn a_log_line_that_ends_in_a_sentence_of_an_upgrade_says_so() {
        for (line, said) in [
            (
                format!("2026-12-29T12:00:00.000000Z  INFO {UPGRADE_BEGINS}"),
                Some(Upgrade::Begins),
            ),
            (
                format!("2026-12-29T12:00:00.000000Z  INFO {UPGRADE_ENDS}"),
                Some(Upgrade::Ends),
            ),
            (format!("{UPGRADE_BEGINS} of no one"), None),
            ("listening".to_owned(), None),
            (String::new(), None),
        ] {
            assert_eq!(Upgrade::of_line(&line), said, "{line:?}");
        }
    }

    #[test]
    fn each_reason_has_its_own_status() {
        assert_eq!(ServeFailure::InUse.code(), 3);
        assert_eq!(ServeFailure::NotWritable.code(), 4);
        assert_eq!(ServeFailure::NewerLibrary.code(), 5);
    }

    #[test]
    fn a_status_names_its_reason_and_others_name_none() {
        assert_eq!(ServeFailure::from_code(3), Some(ServeFailure::InUse));
        assert_eq!(ServeFailure::from_code(4), Some(ServeFailure::NotWritable));
        assert_eq!(ServeFailure::from_code(5), Some(ServeFailure::NewerLibrary));
        for code in [0, 1, 2, 6, -1, 255, 259] {
            assert_eq!(ServeFailure::from_code(code), None, "{code}");
        }
    }
}
