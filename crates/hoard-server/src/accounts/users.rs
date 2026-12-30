//! Users: people with a role. The owner, written by migration 0003, is the one the local
//! socket is trusted as; the others arrive by invite (`pairing`).

use hoard_api::{Role, User, UserChange};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use super::{Error, name};

const COLUMNS: &str = "id, name, role, sensitive_granted, owner, created_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<User> {
    let role: String = row.get(2)?;
    Ok(User {
        id: row.get(0)?,
        name: row.get(1)?,
        role: role_from_column(&role),
        sensitive_granted: row.get(3)?,
        owner: row.get(4)?,
        created_at: row.get(5)?,
    })
}

pub(super) fn role_from_column(role: &str) -> Role {
    match role {
        "viewer" => Role::Viewer,
        "editor" => Role::Editor,
        "admin" => Role::Admin,
        // The column's CHECK allows only the three above.
        _ => Role::Unknown,
    }
}

pub(super) fn role_column(role: Role) -> Result<&'static str, Error> {
    match role {
        Role::Viewer => Ok("viewer"),
        Role::Editor => Ok("editor"),
        Role::Admin => Ok("admin"),
        Role::Unknown => Err(Error::Invalid("no such role".into())),
    }
}

/// Every user, the owner first and then in the order they were added.
pub fn list(connection: &Connection) -> rusqlite::Result<Vec<User>> {
    connection
        .prepare(&format!(
            "SELECT {COLUMNS} FROM users ORDER BY owner DESC, id"
        ))?
        .query_map([], from_row)?
        .collect()
}

pub fn find(connection: &Connection, id: i64) -> rusqlite::Result<Option<User>> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM users WHERE id = ?1"),
            [id],
            from_row,
        )
        .optional()
}

/// The library's owner.
pub fn owner(connection: &Connection) -> rusqlite::Result<User> {
    connection.query_row(
        &format!("SELECT {COLUMNS} FROM users WHERE owner = 1"),
        [],
        from_row,
    )
}

/// Adds a user with neither the sensitive grant nor any device.
pub fn create(tx: &Transaction<'_>, name_text: &str, role: Role) -> Result<User, Error> {
    let name = name(name_text)?;
    let role = role_column(role)?;
    refuse_taken(tx, &name, None)?;
    tx.execute(
        "INSERT INTO users (name, role, created_at) VALUES (?1, ?2, ?3)",
        params![name, role, super::now()],
    )?;
    Ok(find(tx, tx.last_insert_rowid())?.expect("the row was just added"))
}

/// Makes each change `change` holds, or none of them.
pub fn change(tx: &Transaction<'_>, id: i64, change: &UserChange) -> Result<User, Error> {
    let user = find(tx, id)?.ok_or(Error::NotFound)?;
    if let Some(new_name) = &change.name {
        let new_name = name(new_name)?;
        refuse_taken(tx, &new_name, Some(id))?;
        tx.execute(
            "UPDATE users SET name = ?1 WHERE id = ?2",
            params![new_name, id],
        )?;
    }
    if let Some(role) = change.role {
        let column = role_column(role)?;
        if user.owner && role != Role::Admin {
            return Err(Error::Permanent("the library's owner is always an admin"));
        }
        tx.execute(
            "UPDATE users SET role = ?1 WHERE id = ?2",
            params![column, id],
        )?;
    }
    if let Some(granted) = change.sensitive_granted {
        tx.execute(
            "UPDATE users SET sensitive_granted = ?1 WHERE id = ?2",
            params![granted, id],
        )?;
    }
    Ok(find(tx, id)?.expect("the row was there at the start"))
}

/// Removes a user and every device of theirs, cleaning up any unreferenced `blobs` rows
/// held only by their adopted uploads.
pub fn remove(tx: &Transaction<'_>, id: i64) -> Result<(), Error> {
    let user = find(tx, id)?.ok_or(Error::NotFound)?;
    if user.owner {
        return Err(Error::Permanent("the library's owner cannot be removed"));
    }
    crate::uploads::rows::delete_for_user(tx, id)?;
    tx.execute("DELETE FROM users WHERE id = ?1", [id])?;
    Ok(())
}

/// Refuses `name` when a user other than `except` has it, ignoring case.
pub(super) fn refuse_taken(
    tx: &Transaction<'_>,
    name: &str,
    except: Option<i64>,
) -> Result<(), Error> {
    let taken: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM users WHERE name = ?1 AND id IS NOT ?2)",
        params![name, except],
        |row| row.get(0),
    )?;
    if taken { Err(Error::NameTaken) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::new_database;

    #[test]
    fn a_new_library_has_its_owner_as_its_only_user() {
        let connection = new_database();
        let users = list(&connection).unwrap();
        assert_eq!(users.len(), 1, "{users:?}");
        let owner = &users[0];
        assert_eq!(owner.name, "Owner");
        assert_eq!(owner.role, Role::Admin);
        assert!(owner.owner);
        assert!(owner.sensitive_granted);
        assert_eq!(super::owner(&connection).unwrap(), *owner);
    }

    #[test]
    fn a_user_is_added_with_neither_grant_nor_owner() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = create(&tx, " Sam ", Role::Editor).unwrap();
        assert_eq!(sam.name, "Sam");
        assert_eq!(sam.role, Role::Editor);
        assert!(!sam.owner && !sam.sensitive_granted);
        assert_eq!(find(&tx, sam.id).unwrap(), Some(sam.clone()));
        assert_eq!(list(&tx).unwrap().last(), Some(&sam));
    }

    #[test]
    fn a_name_is_taken_ignoring_case() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        create(&tx, "Sam", Role::Viewer).unwrap();
        assert!(matches!(
            create(&tx, "sAM", Role::Viewer),
            Err(Error::NameTaken)
        ));
        assert!(matches!(
            create(&tx, "owner", Role::Viewer),
            Err(Error::NameTaken)
        ));
    }

    #[test]
    fn an_unknown_role_is_invalid() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        assert!(matches!(
            create(&tx, "Sam", Role::Unknown),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn a_change_renames_regrades_and_grants() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = create(&tx, "Sam", Role::Viewer).unwrap();
        let changed = change(
            &tx,
            sam.id,
            &UserChange {
                name: Some("Samantha".into()),
                role: Some(Role::Editor),
                sensitive_granted: Some(true),
            },
        )
        .unwrap();
        assert_eq!(changed.name, "Samantha");
        assert_eq!(changed.role, Role::Editor);
        assert!(changed.sensitive_granted);
        let unchanged = change(&tx, sam.id, &UserChange::default()).unwrap();
        assert_eq!(unchanged, changed);
    }

    #[test]
    fn a_user_may_take_their_own_name_in_other_case() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = create(&tx, "Sam", Role::Viewer).unwrap();
        let renamed = change(
            &tx,
            sam.id,
            &UserChange {
                name: Some("SAM".into()),
                ..UserChange::default()
            },
        )
        .unwrap();
        assert_eq!(renamed.name, "SAM");
    }

    #[test]
    fn a_refused_change_is_found_out() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = create(&tx, "Sam", Role::Viewer).unwrap();
        let rename = |name: &str| UserChange {
            name: Some(name.into()),
            ..UserChange::default()
        };
        assert!(matches!(
            change(&tx, sam.id, &rename("owner")),
            Err(Error::NameTaken)
        ));
        assert!(matches!(
            change(&tx, sam.id, &rename(" ")),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            change(&tx, 999, &rename("x")),
            Err(Error::NotFound)
        ));
    }

    #[test]
    fn the_owner_stays_an_admin_but_may_be_renamed_and_granted() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let owner = super::owner(&tx).unwrap();
        for role in [Role::Viewer, Role::Editor] {
            let demote = UserChange {
                role: Some(role),
                ..UserChange::default()
            };
            assert!(matches!(
                change(&tx, owner.id, &demote),
                Err(Error::Permanent(_))
            ));
        }
        let withdraw = UserChange {
            sensitive_granted: Some(false),
            ..UserChange::default()
        };
        assert!(!change(&tx, owner.id, &withdraw).unwrap().sensitive_granted);
        let changed = change(
            &tx,
            owner.id,
            &UserChange {
                name: Some("Dana".into()),
                role: Some(Role::Admin),
                sensitive_granted: Some(true),
            },
        )
        .unwrap();
        assert_eq!(changed.name, "Dana");
        assert!(changed.owner && changed.sensitive_granted);
    }

    #[test]
    fn removing_a_user_removes_their_devices_but_never_the_owner() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = create(&tx, "Sam", Role::Viewer).unwrap();
        crate::accounts::devices::create(&tx, sam.id, "Phone").unwrap();
        remove(&tx, sam.id).unwrap();
        assert_eq!(find(&tx, sam.id).unwrap(), None);
        assert!(
            crate::accounts::devices::list(&tx, sam.id)
                .unwrap()
                .is_empty()
        );
        assert!(matches!(remove(&tx, sam.id), Err(Error::NotFound)));
        let owner = super::owner(&tx).unwrap();
        assert!(matches!(remove(&tx, owner.id), Err(Error::Permanent(_))));
    }

    #[test]
    fn the_schema_itself_keeps_the_owner() {
        let connection = new_database();
        let refused = |sql: &str| {
            let error = connection.execute(sql, []).unwrap_err();
            assert!(error.to_string().contains("owner"), "{sql}: {error}");
        };
        refused("DELETE FROM users WHERE owner = 1");
        refused("UPDATE users SET owner = 0");
        let demoted = connection.execute("UPDATE users SET role = 'viewer' WHERE owner = 1", []);
        assert!(demoted.unwrap_err().to_string().contains("CHECK"));
        let second = connection.execute(
            "INSERT INTO users (name, role, owner, created_at) VALUES ('Two', 'admin', 1, 0)",
            [],
        );
        assert!(second.unwrap_err().to_string().contains("UNIQUE"));
    }

    #[test]
    fn a_removed_users_id_is_never_given_again() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = create(&tx, "Sam", Role::Viewer).unwrap();
        remove(&tx, sam.id).unwrap();
        let alex = create(&tx, "Alex", Role::Viewer).unwrap();
        assert!(alex.id > sam.id);
    }

    #[test]
    fn removing_a_user_cleans_up_unreferenced_blobs_of_their_adopted_uploads() {
        use crate::blobs::{BlobId, Stored};
        use crate::items::{self, NewAttachment, NewItem, NewVersion};
        use crate::uploads::{UploadId, rows};
        use hoard_api::{AttachmentRole, Kind};

        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let owner = super::owner(&tx).unwrap();
        let sam = create(&tx, "Sam", Role::Editor).unwrap();
        let alex = create(&tx, "Alex", Role::Editor).unwrap();

        let only_sam = BlobId::of(b"only sam");
        let shared_with_alex = BlobId::of(b"shared with alex");
        let shared_with_version = BlobId::of(b"shared with version");
        let shared_with_attachment = BlobId::of(b"shared with attachment");

        for blob in [only_sam, shared_with_alex] {
            tx.execute(
                "INSERT INTO blobs (id, size) VALUES (?1, 10)",
                [blob.to_string()],
            )
            .unwrap();
        }
        items::create(
            &tx,
            &NewItem {
                pages: vec![NewVersion {
                    blob: Stored {
                        id: shared_with_version,
                        size: 10,
                    },
                    file_name: None,
                    media_type: None,
                    kind: Kind::Image,
                }],
                attachments: vec![NewAttachment {
                    role: AttachmentRole::Other,
                    blob: Stored {
                        id: shared_with_attachment,
                        size: 10,
                    },
                    file_name: None,
                    media_type: None,
                }],
            },
            owner.id,
        )
        .unwrap();

        // Sam has two adopted uploads referencing `only_sam` plus one for each shared blob.
        for blob in [
            only_sam,
            only_sam,
            shared_with_alex,
            shared_with_version,
            shared_with_attachment,
        ] {
            let id = UploadId::generate().unwrap();
            rows::insert(&tx, &id, sam.id, 10, "", 1).unwrap();
            rows::set_blob(&tx, &id, &blob).unwrap();
        }
        // Alex also has an adopted upload referencing `shared_with_alex`.
        let alex_upload = UploadId::generate().unwrap();
        rows::insert(&tx, &alex_upload, alex.id, 10, "", 1).unwrap();
        rows::set_blob(&tx, &alex_upload, &shared_with_alex).unwrap();

        remove(&tx, sam.id).unwrap();

        let mut remaining: Vec<String> = tx
            .prepare("SELECT id FROM blobs ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let mut expected = vec![
            shared_with_alex.to_string(),
            shared_with_version.to_string(),
            shared_with_attachment.to_string(),
        ];
        remaining.sort();
        expected.sort();
        assert_eq!(remaining, expected);
    }
}
