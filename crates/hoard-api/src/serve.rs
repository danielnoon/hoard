//! How `hoard-server serve` says why it could not start: by its exit status, which the
//! app that supervises it puts into words (docs/design/server.md). Not part of the HTTP
//! API.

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
    use super::ServeFailure;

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
