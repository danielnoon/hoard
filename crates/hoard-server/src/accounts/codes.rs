//! Pairing codes: an invite for a new user, or a code that adds a device to its maker
//! (docs/design/auth.md). Only a code's hash is kept. A code is used once, in the write
//! that makes the user and the device, and a refused use leaves it as it was.

use hoard_api::{CodeContents, CodeKind, CodeState, CodeStatus, Device, Role, User};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::{Error, devices, name, users};
use crate::auth::{Capability, Code, Token, capabilities};

/// How long an invite lasts: 24 hours.
pub const INVITE_LIFETIME_MS: i64 = 24 * 60 * 60 * 1000;
/// How long an add-a-device code lasts: 10 minutes.
pub const DEVICE_CODE_LIFETIME_MS: i64 = 10 * 60 * 1000;
/// How long after `expires_at` a pairing code row is kept before pruning: 24 hours.
pub const PRUNE_AFTER_MS: i64 = 24 * 60 * 60 * 1000;

/// A code just made, without the code itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeRow {
    pub id: i64,
    pub kind: CodeKind,
    pub expires_at: i64,
}

/// Which code a use used, and who made it: whom to tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Used {
    pub code: i64,
    pub maker: i64,
}

/// A code's row, as the queries read it.
struct Found {
    id: i64,
    kind: CodeKind,
    made_by: i64,
    name: Option<String>,
    role: Option<String>,
    expires_at: i64,
    used_at: Option<i64>,
    used_by_name: Option<String>,
}

const COLUMNS: &str = "id, kind, made_by, name, role, expires_at, used_at, used_by_name";

fn kind_from_column(kind: &str) -> CodeKind {
    match kind {
        "invite" => CodeKind::Invite,
        "device" => CodeKind::Device,
        // The column's CHECK allows only the two above.
        _ => CodeKind::Unknown,
    }
}

fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Found> {
    let kind: String = row.get(1)?;
    Ok(Found {
        id: row.get(0)?,
        kind: kind_from_column(&kind),
        made_by: row.get(2)?,
        name: row.get(3)?,
        role: row.get(4)?,
        expires_at: row.get(5)?,
        used_at: row.get(6)?,
        used_by_name: row.get(7)?,
    })
}

fn by_code(connection: &Connection, code: &Code) -> Result<Found, Error> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM pairing_codes WHERE code_hash = ?1"),
            [code.hash()],
            from_row,
        )
        .optional()?
        .ok_or(Error::NotFound)
}

/// The row of `id`, if `maker` made it.
fn by_id(connection: &Connection, maker: i64, id: i64) -> Result<Found, Error> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM pairing_codes WHERE id = ?1 AND made_by = ?2"),
            params![id, maker],
            from_row,
        )
        .optional()?
        .ok_or(Error::NotFound)
}

/// Refuses an invite whose maker can no longer administer, as if it were not there. The
/// code is left as it was, so it works again if the maker is made an admin again.
fn require_maker_can_invite(connection: &Connection, found: &Found) -> Result<(), Error> {
    if found.kind != CodeKind::Invite {
        return Ok(());
    }
    let maker = users::find(connection, found.made_by)?
        .expect("a code's maker is there, by its foreign key");
    if capabilities(maker.role).contains(&Capability::Administer) {
        Ok(())
    } else {
        Err(Error::NotFound)
    }
}

/// Refuses a code that was used, or that is past its time at `now`.
fn require_usable(found: &Found, now: i64) -> Result<(), Error> {
    if found.used_at.is_some() {
        Err(Error::CodeUsed)
    } else if now >= found.expires_at {
        Err(Error::CodeExpired)
    } else {
        Ok(())
    }
}

fn insert(
    tx: &Transaction<'_>,
    kind: &str,
    made_by: i64,
    invitee: Option<(&str, &str)>,
    lifetime: i64,
    now: i64,
) -> Result<(CodeRow, Code), Error> {
    let code = Code::generate().map_err(Error::Random)?;
    let expires_at = now.saturating_add(lifetime);
    tx.execute(
        "INSERT INTO pairing_codes (code_hash, kind, made_by, name, role, created_at, expires_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            code.hash(),
            kind,
            made_by,
            invitee.map(|(name, _)| name),
            invitee.map(|(_, role)| role),
            now,
            expires_at
        ],
    )?;
    let row = CodeRow {
        id: tx.last_insert_rowid(),
        kind: kind_from_column(kind),
        expires_at,
    };
    Ok((row, code))
}

/// Makes an invite for a new user called `name_text`, who will have `role`. A name
/// another user has is refused now, and again when the invite is used.
pub fn make_invite(
    tx: &Transaction<'_>,
    made_by: i64,
    name_text: &str,
    role: Role,
    now: i64,
) -> Result<(CodeRow, Code), Error> {
    let name = name(name_text)?;
    let role = users::role_column(role)?;
    users::refuse_taken(tx, &name, None)?;
    insert(
        tx,
        "invite",
        made_by,
        Some((&name, role)),
        INVITE_LIFETIME_MS,
        now,
    )
}

/// Makes a code that adds a device to `user_id`.
pub fn make_for_device(
    tx: &Transaction<'_>,
    user_id: i64,
    now: i64,
) -> Result<(CodeRow, Code), Error> {
    users::find(tx, user_id)?.ok_or(Error::NotFound)?;
    insert(tx, "device", user_id, None, DEVICE_CODE_LIFETIME_MS, now)
}

/// What `code` carries, without using it. `library_name` is the library's.
pub fn read(
    connection: &Connection,
    code: &Code,
    library_name: &str,
    now: i64,
) -> Result<CodeContents, Error> {
    let found = by_code(connection, code)?;
    require_maker_can_invite(connection, &found)?;
    require_usable(&found, now)?;
    let (user_name, role) = match (found.name, found.role) {
        (Some(name), Some(role)) => (name, users::role_from_column(&role)),
        _ => {
            let maker = users::find(connection, found.made_by)?
                .expect("a code's maker is there, by its foreign key");
            (maker.name, maker.role)
        }
    };
    Ok(CodeContents {
        kind: found.kind,
        library_name: library_name.to_owned(),
        user_name,
        role,
        expires_at: found.expires_at,
    })
}

/// Uses `code` once: makes the user, for an invite, and a device called `device_name`,
/// and marks the code used. The caller's transaction rolls all of it back on an error;
/// a refused use leaves the code as it was.
pub fn use_code(
    tx: &Transaction<'_>,
    code: &Code,
    device_name: &str,
    now: i64,
) -> Result<(User, Device, Token, Used), Error> {
    let found = by_code(tx, code)?;
    require_maker_can_invite(tx, &found)?;
    require_usable(&found, now)?;
    let device_name = name(device_name)?;
    let user = match (&found.name, &found.role) {
        (Some(name), Some(role)) => users::create(tx, name, users::role_from_column(role))?,
        _ => users::find(tx, found.made_by)?.expect("a code's maker is there, by its foreign key"),
    };
    let (device, token) = devices::create(tx, user.id, &device_name)?;
    // The row is changed only while it is unused, and exactly one row must change, so a
    // second use fails whatever order the two ran in.
    let changed = tx.execute(
        "UPDATE pairing_codes SET used_at = ?1, used_by_name = ?2 \
         WHERE id = ?3 AND used_at IS NULL",
        params![now, device.name, found.id],
    )?;
    if changed != 1 {
        return Err(Error::CodeUsed);
    }
    let used = Used {
        code: found.id,
        maker: found.made_by,
    };
    Ok((user, device, token, used))
}

/// Where `maker`'s code `id` stands at `now`. Another user's code is not found.
pub fn state(connection: &Connection, maker: i64, id: i64, now: i64) -> Result<CodeState, Error> {
    let found = by_id(connection, maker, id)?;
    let state = if found.used_at.is_some() {
        CodeStatus::Used
    } else if now >= found.expires_at {
        CodeStatus::Expired
    } else {
        CodeStatus::Waiting
    };
    Ok(CodeState {
        id: found.id,
        kind: found.kind,
        expires_at: found.expires_at,
        state,
        used_at: found.used_at,
        used_by: found.used_by_name,
    })
}

/// Withdraws `maker`'s unused code `id`. Another user's code is not found; a used one
/// is kept, as the record of what it did.
pub fn withdraw(tx: &Transaction<'_>, maker: i64, id: i64) -> Result<(), Error> {
    let found = by_id(tx, maker, id)?;
    if found.used_at.is_some() {
        return Err(Error::CodeUsed);
    }
    tx.execute("DELETE FROM pairing_codes WHERE id = ?1", [id])?;
    Ok(())
}

/// Deletes pairing codes whose `expires_at` is at least [`PRUNE_AFTER_MS`] before `now`,
/// returning how many rows were removed.
pub fn prune(tx: &Transaction<'_>, now: i64) -> Result<usize, Error> {
    let cutoff = now.saturating_sub(PRUNE_AFTER_MS);
    Ok(tx.execute("DELETE FROM pairing_codes WHERE expires_at <= ?1", [cutoff])?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::new_database;

    const NOW: i64 = 1_000_000;

    fn owner(connection: &Connection) -> i64 {
        users::owner(connection).unwrap().id
    }

    #[test]
    fn an_invite_makes_the_user_and_the_device_and_is_used_once() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let admin = owner(&tx);
        let (row, code) = make_invite(&tx, admin, " Sam ", Role::Editor, NOW).unwrap();
        assert_eq!(row.expires_at, NOW + INVITE_LIFETIME_MS);
        assert_eq!(row.kind, CodeKind::Invite);

        let contents = read(&tx, &code, "Lounge", NOW).unwrap();
        assert_eq!(contents.user_name, "Sam");
        assert_eq!(contents.role, Role::Editor);
        assert_eq!(contents.kind, CodeKind::Invite);
        read(&tx, &code, "Lounge", NOW).expect("reading does not use it");

        let (user, device, token, used) = use_code(&tx, &code, " Phone ", NOW + 5).unwrap();
        assert_eq!((user.name.as_str(), user.role), ("Sam", Role::Editor));
        assert_eq!(device.name, "Phone");
        assert_eq!(device.user_id, user.id);
        assert_eq!(
            used,
            Used {
                code: row.id,
                maker: owner(&tx)
            }
        );
        assert_eq!(
            devices::holder(&tx, &token).unwrap().unwrap().device,
            device
        );

        assert!(matches!(
            use_code(&tx, &code, "Tablet", NOW + 6),
            Err(Error::CodeUsed)
        ));
        assert!(matches!(
            read(&tx, &code, "Lounge", NOW + 6),
            Err(Error::CodeUsed)
        ));
        let state = state(&tx, admin, row.id, NOW + 6).unwrap();
        assert_eq!(state.state, CodeStatus::Used);
        assert_eq!(state.used_at, Some(NOW + 5));
        assert_eq!(state.used_by.as_deref(), Some("Phone"));
    }

    #[test]
    fn a_device_code_adds_a_device_to_its_maker() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = users::create(&tx, "Sam", Role::Viewer).unwrap();
        let (row, code) = make_for_device(&tx, sam.id, NOW).unwrap();
        assert_eq!(row.expires_at, NOW + DEVICE_CODE_LIFETIME_MS);
        let contents = read(&tx, &code, "Lounge", NOW).unwrap();
        assert_eq!(contents.kind, CodeKind::Device);
        assert_eq!(contents.user_name, "Sam");
        assert_eq!(contents.role, Role::Viewer);
        let (user, device, _, _) = use_code(&tx, &code, "Tablet", NOW).unwrap();
        assert_eq!(user, sam);
        assert_eq!(device.user_id, sam.id);
        assert_eq!(users::list(&tx).unwrap().len(), 2);
    }

    #[test]
    fn a_code_expires_at_its_time_exactly() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let (row, code) = make_for_device(&tx, owner(&tx), NOW).unwrap();
        let last = row.expires_at - 1;
        read(&tx, &code, "L", last).unwrap();
        assert!(matches!(
            read(&tx, &code, "L", row.expires_at),
            Err(Error::CodeExpired)
        ));
        assert!(matches!(
            use_code(&tx, &code, "Tablet", row.expires_at),
            Err(Error::CodeExpired)
        ));
        let maker = owner(&tx);
        assert_eq!(
            state(&tx, maker, row.id, last).unwrap().state,
            CodeStatus::Waiting
        );
        assert_eq!(
            state(&tx, maker, row.id, row.expires_at).unwrap().state,
            CodeStatus::Expired
        );
        use_code(&tx, &code, "Tablet", last).expect("one millisecond before, it works");
    }

    #[test]
    fn a_refused_use_leaves_the_code_unused_and_makes_nothing() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let admin = owner(&tx);
        let (row, code) = make_invite(&tx, admin, "Sam", Role::Viewer, NOW).unwrap();
        // A name taken since.
        users::create(&tx, "sam", Role::Viewer).unwrap();
        assert!(matches!(
            use_code(&tx, &code, "Phone", NOW),
            Err(Error::NameTaken)
        ));
        // An invalid device name.
        let (row2, code2) = make_invite(&tx, admin, "Alex", Role::Viewer, NOW).unwrap();
        assert!(matches!(
            use_code(&tx, &code2, "  ", NOW),
            Err(Error::Invalid(_))
        ));
        assert_eq!(users::list(&tx).unwrap().len(), 2, "owner and sam");
        assert_eq!(devices::list(&tx, admin).unwrap().len(), 1);
        for (id, code) in [(row.id, &code), (row2.id, &code2)] {
            assert_eq!(
                state(&tx, admin, id, NOW).unwrap().state,
                CodeStatus::Waiting
            );
            read(&tx, code, "L", NOW).unwrap();
        }
        use_code(&tx, &code2, "Phone", NOW).expect("the code still works");
    }

    #[test]
    fn an_invite_for_a_name_that_is_taken_is_not_made() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let admin = owner(&tx);
        assert!(matches!(
            make_invite(&tx, admin, "OWNER", Role::Viewer, NOW),
            Err(Error::NameTaken)
        ));
        assert!(matches!(
            make_invite(&tx, admin, "", Role::Viewer, NOW),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            make_invite(&tx, admin, "Sam", Role::Unknown, NOW),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn an_unknown_code_is_not_found_and_only_the_hash_is_kept() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let (_, code) = make_for_device(&tx, owner(&tx), NOW).unwrap();
        assert!(matches!(
            read(&tx, &Code::generate().unwrap(), "L", NOW),
            Err(Error::NotFound)
        ));
        let stored: Vec<u8> = tx
            .query_row("SELECT code_hash FROM pairing_codes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, code.hash());
    }

    #[test]
    fn only_the_maker_sees_a_codes_state_or_withdraws_it() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = users::create(&tx, "Sam", Role::Viewer).unwrap();
        let (row, code) = make_for_device(&tx, sam.id, NOW).unwrap();
        let admin = owner(&tx);
        assert!(matches!(
            state(&tx, admin, row.id, NOW),
            Err(Error::NotFound)
        ));
        assert!(matches!(withdraw(&tx, admin, row.id), Err(Error::NotFound)));
        assert!(matches!(state(&tx, sam.id, 999, NOW), Err(Error::NotFound)));
        withdraw(&tx, sam.id, row.id).unwrap();
        assert!(matches!(read(&tx, &code, "L", NOW), Err(Error::NotFound)));
        assert!(matches!(
            use_code(&tx, &code, "Tablet", NOW),
            Err(Error::NotFound)
        ));
        assert!(matches!(
            state(&tx, sam.id, row.id, NOW),
            Err(Error::NotFound)
        ));
    }

    #[test]
    fn a_used_code_is_not_withdrawn_and_a_removed_makers_codes_go_with_them() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = users::create(&tx, "Sam", Role::Viewer).unwrap();
        let (row, code) = make_for_device(&tx, sam.id, NOW).unwrap();
        use_code(&tx, &code, "Tablet", NOW).unwrap();
        assert!(matches!(
            withdraw(&tx, sam.id, row.id),
            Err(Error::CodeUsed)
        ));
        users::remove(&tx, sam.id).unwrap();
        assert!(matches!(read(&tx, &code, "L", NOW), Err(Error::NotFound)));
    }

    #[test]
    fn an_invite_works_only_while_its_maker_can_administer() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let ada = users::create(&tx, "Ada", Role::Admin).unwrap();
        let (row, code) = make_invite(&tx, ada.id, "Sam", Role::Admin, NOW).unwrap();
        let demote = |role| {
            users::change(
                &tx,
                ada.id,
                &hoard_api::UserChange {
                    role: Some(role),
                    ..Default::default()
                },
            )
            .unwrap()
        };
        demote(Role::Viewer);
        assert!(matches!(read(&tx, &code, "L", NOW), Err(Error::NotFound)));
        assert!(matches!(
            use_code(&tx, &code, "Phone", NOW),
            Err(Error::NotFound)
        ));
        assert_eq!(users::list(&tx).unwrap().len(), 2, "owner and Ada");
        assert_eq!(
            state(&tx, ada.id, row.id, NOW).unwrap().state,
            CodeStatus::Waiting
        );
        demote(Role::Admin);
        read(&tx, &code, "L", NOW).unwrap();
        use_code(&tx, &code, "Phone", NOW).unwrap();
    }

    #[test]
    fn a_device_code_does_not_depend_on_its_makers_capabilities() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = users::create(&tx, "Sam", Role::Viewer).unwrap();
        let (_, code) = make_for_device(&tx, sam.id, NOW).unwrap();
        use_code(&tx, &code, "Tablet", NOW).unwrap();
    }

    #[test]
    fn pruning_removes_only_codes_past_the_retention_cutoff() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let admin = owner(&tx);

        let now = 10 * PRUNE_AFTER_MS;
        let cutoff = now - PRUNE_AFTER_MS;

        // Codes that should be pruned: expired and used at or before the cutoff.
        let (old_expired, _) = make_for_device(&tx, admin, NOW).unwrap();
        tx.execute(
            "UPDATE pairing_codes SET expires_at = ?1 WHERE id = ?2",
            params![cutoff, old_expired.id],
        )
        .unwrap();

        let (older_used, older_used_code) = make_for_device(&tx, admin, NOW).unwrap();
        use_code(&tx, &older_used_code, "Old Phone", NOW).unwrap();
        tx.execute(
            "UPDATE pairing_codes SET expires_at = ?1 WHERE id = ?2",
            params![cutoff - 1, older_used.id],
        )
        .unwrap();

        // Codes that should stay: 1 ms newer than cutoff (expired, used, and waiting).
        let (recent_expired, _) = make_for_device(&tx, admin, NOW).unwrap();
        tx.execute(
            "UPDATE pairing_codes SET expires_at = ?1 WHERE id = ?2",
            params![cutoff + 1, recent_expired.id],
        )
        .unwrap();

        let (recent_used, recent_used_code) = make_for_device(&tx, admin, NOW).unwrap();
        use_code(&tx, &recent_used_code, "Recent Phone", NOW).unwrap();
        tx.execute(
            "UPDATE pairing_codes SET expires_at = ?1 WHERE id = ?2",
            params![cutoff + 1, recent_used.id],
        )
        .unwrap();

        let (waiting, _) = make_for_device(&tx, admin, now).unwrap();

        let pruned = prune(&tx, now).unwrap();
        assert_eq!(pruned, 2);

        assert!(matches!(
            state(&tx, admin, old_expired.id, now),
            Err(Error::NotFound)
        ));
        assert!(matches!(
            state(&tx, admin, older_used.id, now),
            Err(Error::NotFound)
        ));
        assert_eq!(
            state(&tx, admin, recent_expired.id, now).unwrap().state,
            CodeStatus::Expired
        );
        assert_eq!(
            state(&tx, admin, recent_used.id, now).unwrap().state,
            CodeStatus::Used
        );
        assert_eq!(
            state(&tx, admin, waiting.id, now).unwrap().state,
            CodeStatus::Waiting
        );
    }
}
