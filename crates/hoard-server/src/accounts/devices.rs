//! Devices: a user's client installations. A paired device holds a token, of which only
//! the hash is kept; the local device, the computer the server runs on, holds none.
//! Revoking a device deletes it, so its token matches nothing afterwards.

use hoard_api::{Device, DeviceChange, User};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use super::{Error, name, users};
use crate::auth::{Principal, Token};

const COLUMNS: &str = "id, user_id, name, local, shows_sensitive, created_at, last_seen_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<Device> {
    Ok(Device {
        id: row.get(0)?,
        user_id: row.get(1)?,
        name: row.get(2)?,
        local: row.get(3)?,
        shows_sensitive: row.get(4)?,
        created_at: row.get(5)?,
        last_seen_at: row.get(6)?,
    })
}

/// How old `last_seen_at` may get before a request updates it, in milliseconds: a
/// minute or more. A request does not cost a write each time; "last seen" is to the
/// minute.
pub const SEEN_EVERY_MS: i64 = 60_000;

/// Pairs a new device to a user. Returns it with its token, which is shown to the
/// device once and kept nowhere.
pub fn create(
    tx: &Transaction<'_>,
    user_id: i64,
    name_text: &str,
) -> Result<(Device, Token), Error> {
    let name = name(name_text)?;
    users::find(tx, user_id)?.ok_or(Error::NotFound)?;
    let token = Token::generate().map_err(Error::Random)?;
    tx.execute(
        "INSERT INTO devices (user_id, name, token_hash, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![user_id, name, token.hash(), super::now()],
    )?;
    let device = find(tx, tx.last_insert_rowid())?.expect("the row was just added");
    Ok((device, token))
}

fn find(connection: &Connection, id: i64) -> rusqlite::Result<Option<Device>> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM devices WHERE id = ?1"),
            [id],
            from_row,
        )
        .optional()
}

/// A user's devices, the local one first and then in the order they were paired.
pub fn list(connection: &Connection, user_id: i64) -> rusqlite::Result<Vec<Device>> {
    connection
        .prepare(&format!(
            "SELECT {COLUMNS} FROM devices WHERE user_id = ?1 ORDER BY local DESC, id"
        ))?
        .query_map([user_id], from_row)?
        .collect()
}

/// Who asks over the local socket: the owner, on the local device.
pub fn local(connection: &Connection) -> rusqlite::Result<Principal> {
    let id = connection.query_row("SELECT id FROM devices WHERE local = 1", [], |row| {
        row.get(0)
    })?;
    Ok(principal(connection, id)?.expect("the local device was just found"))
}

/// Who holds `token`, if any device does.
pub fn holder(connection: &Connection, token: &Token) -> rusqlite::Result<Option<Principal>> {
    let Some(id) = connection
        .query_row(
            "SELECT id FROM devices WHERE token_hash = ?1",
            [token.hash()],
            |row| row.get(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    principal(connection, id)
}

/// The hash of a device's token. None for a device that is not there, and for the local
/// device, which has no token.
pub fn token_hash(connection: &Connection, device_id: i64) -> rusqlite::Result<Option<[u8; 32]>> {
    let hash = connection
        .query_row(
            "SELECT token_hash FROM devices WHERE id = ?1",
            [device_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(hash.flatten())
}

/// The device with `device_id` and its user, if the device is still there.
pub fn principal(connection: &Connection, device_id: i64) -> rusqlite::Result<Option<Principal>> {
    let Some(device) = find(connection, device_id)? else {
        return Ok(None);
    };
    let user: User = users::find(connection, device.user_id)?
        .expect("a device's user is there, by its foreign key");
    Ok(Some(Principal { user, device }))
}

/// Revokes one of `user_id`'s devices. A device of another user is not found.
pub fn revoke(tx: &Transaction<'_>, user_id: i64, device_id: i64) -> Result<(), Error> {
    let device = find(tx, device_id)?
        .filter(|device| device.user_id == user_id)
        .ok_or(Error::NotFound)?;
    if device.local {
        return Err(Error::Permanent(
            "the computer the server runs on cannot be revoked",
        ));
    }
    tx.execute("DELETE FROM devices WHERE id = ?1", [device_id])?;
    Ok(())
}

/// Makes each change `change` holds to a device, or none of them.
pub fn change(
    tx: &Transaction<'_>,
    device_id: i64,
    change: &DeviceChange,
) -> Result<Device, Error> {
    find(tx, device_id)?.ok_or(Error::NotFound)?;
    if let Some(new_name) = &change.name {
        let new_name = name(new_name)?;
        tx.execute(
            "UPDATE devices SET name = ?1 WHERE id = ?2",
            params![new_name, device_id],
        )?;
    }
    if let Some(shows) = change.shows_sensitive {
        tx.execute(
            "UPDATE devices SET shows_sensitive = ?1 WHERE id = ?2",
            params![shows, device_id],
        )?;
    }
    Ok(find(tx, device_id)?.expect("the row was there at the start"))
}

/// Whether a device last seen at `last_seen_at` is to be marked seen at `now`.
pub fn due_to_be_seen(last_seen_at: Option<i64>, now: i64) -> bool {
    last_seen_at.is_none_or(|seen| now - seen >= SEEN_EVERY_MS)
}

/// Records that a device made a request at `now`. A device revoked meanwhile is left
/// revoked.
pub fn seen(tx: &Transaction<'_>, device_id: i64, now: i64) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE devices SET last_seen_at = ?1 WHERE id = ?2",
        params![now, device_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use hoard_api::Role;

    use super::*;
    use crate::accounts::new_database;

    #[test]
    fn a_new_library_has_one_local_device_of_the_owner() {
        let connection = new_database();
        let local = local(&connection).unwrap();
        assert!(local.user.owner);
        assert!(local.device.local);
        assert_eq!(local.device.user_id, local.user.id);
        assert_eq!(local.device.name, "This computer");
        assert!(!local.device.shows_sensitive);
        assert_eq!(local.device.last_seen_at, None);
        assert_eq!(
            list(&connection, local.user.id).unwrap(),
            vec![local.device]
        );
    }

    #[test]
    fn a_paired_device_is_found_by_its_token_and_only_by_it() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = users::create(&tx, "Sam", Role::Viewer).unwrap();
        let (phone, token) = create(&tx, sam.id, " Phone ").unwrap();
        assert_eq!(phone.name, "Phone");
        assert!(!phone.local && !phone.shows_sensitive);
        let found = holder(&tx, &token).unwrap().unwrap();
        assert_eq!(found.user, sam);
        assert_eq!(found.device, phone);
        assert_eq!(holder(&tx, &Token::generate().unwrap()).unwrap(), None);
    }

    #[test]
    fn only_the_tokens_hash_is_kept() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let owner = users::owner(&tx).unwrap();
        let (device, token) = create(&tx, owner.id, "Laptop").unwrap();
        let stored: Vec<u8> = tx
            .query_row(
                "SELECT token_hash FROM devices WHERE id = ?1",
                [device.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, token.hash());
        let written = token.to_string();
        let anywhere: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM devices WHERE hex(token_hash) = upper(?1) \
                 OR CAST(token_hash AS TEXT) = ?1 OR name = ?1)",
                [&written],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!anywhere);
    }

    #[test]
    fn a_token_hash_is_a_paired_devices_until_it_is_revoked() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = users::create(&tx, "Sam", Role::Viewer).unwrap();
        let (phone, token) = create(&tx, sam.id, "Phone").unwrap();
        assert_eq!(token_hash(&tx, phone.id).unwrap(), Some(token.hash()));
        assert_eq!(token_hash(&tx, 999).unwrap(), None);
        let local = local(&tx).unwrap();
        assert_eq!(token_hash(&tx, local.device.id).unwrap(), None);
        revoke(&tx, sam.id, phone.id).unwrap();
        assert_eq!(token_hash(&tx, phone.id).unwrap(), None);
    }

    #[test]
    fn a_principal_is_read_by_its_devices_id_until_the_device_is_gone() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = users::create(&tx, "Sam", Role::Viewer).unwrap();
        let (phone, token) = create(&tx, sam.id, "Phone").unwrap();
        assert_eq!(
            principal(&tx, phone.id).unwrap(),
            holder(&tx, &token).unwrap()
        );
        let local = local(&tx).unwrap();
        assert_eq!(principal(&tx, local.device.id).unwrap(), Some(local));
        revoke(&tx, sam.id, phone.id).unwrap();
        assert_eq!(principal(&tx, phone.id).unwrap(), None);
        let (tablet, _) = create(&tx, sam.id, "Tablet").unwrap();
        users::remove(&tx, sam.id).unwrap();
        assert_eq!(principal(&tx, tablet.id).unwrap(), None);
    }

    #[test]
    fn a_device_for_no_user_is_not_paired() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        assert!(matches!(create(&tx, 999, "Phone"), Err(Error::NotFound)));
        assert!(matches!(create(&tx, 1, "  "), Err(Error::Invalid(_))));
    }

    #[test]
    fn a_revoked_devices_token_matches_nothing() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = users::create(&tx, "Sam", Role::Viewer).unwrap();
        let (phone, token) = create(&tx, sam.id, "Phone").unwrap();
        let (tablet, _) = create(&tx, sam.id, "Tablet").unwrap();
        revoke(&tx, sam.id, phone.id).unwrap();
        assert_eq!(holder(&tx, &token).unwrap(), None);
        assert_eq!(list(&tx, sam.id).unwrap(), vec![tablet]);
        assert!(matches!(
            revoke(&tx, sam.id, phone.id),
            Err(Error::NotFound)
        ));
    }

    #[test]
    fn another_users_device_is_not_found_and_the_local_one_stays() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let sam = users::create(&tx, "Sam", Role::Admin).unwrap();
        let alex = users::create(&tx, "Alex", Role::Viewer).unwrap();
        let (phone, _) = create(&tx, alex.id, "Phone").unwrap();
        assert!(matches!(
            revoke(&tx, sam.id, phone.id),
            Err(Error::NotFound)
        ));
        let local = local(&tx).unwrap();
        assert!(matches!(
            revoke(&tx, local.user.id, local.device.id),
            Err(Error::Permanent(_))
        ));
        let error = tx
            .execute("DELETE FROM devices WHERE local = 1", [])
            .unwrap_err();
        assert!(error.to_string().contains("local device"), "{error}");
    }

    #[test]
    fn a_device_is_renamed_and_opts_in() {
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let local = local(&tx).unwrap();
        let changed = change(
            &tx,
            local.device.id,
            &DeviceChange {
                name: Some("Desk".into()),
                shows_sensitive: Some(true),
            },
        )
        .unwrap();
        assert_eq!(changed.name, "Desk");
        assert!(changed.shows_sensitive);
        let off = change(
            &tx,
            local.device.id,
            &DeviceChange {
                shows_sensitive: Some(false),
                ..DeviceChange::default()
            },
        )
        .unwrap();
        assert!(!off.shows_sensitive);
        assert_eq!(off.name, "Desk");
        assert!(matches!(
            change(&tx, 999, &DeviceChange::default()),
            Err(Error::NotFound)
        ));
    }

    #[test]
    fn last_seen_is_to_the_minute() {
        assert!(due_to_be_seen(None, 0));
        assert!(!due_to_be_seen(Some(1_000), 1_000 + SEEN_EVERY_MS - 1));
        assert!(due_to_be_seen(Some(1_000), 1_000 + SEEN_EVERY_MS));
        let mut connection = new_database();
        let tx = connection.transaction().unwrap();
        let local = local(&tx).unwrap();
        seen(&tx, local.device.id, 12_345).unwrap();
        assert_eq!(super::local(&tx).unwrap().device.last_seen_at, Some(12_345));
    }

    #[test]
    fn the_schema_itself_keeps_tokens_hashed_and_the_local_device_tokenless() {
        let connection = new_database();
        let insert = |token_hash: &str, local: i64| {
            connection.execute(
                &format!(
                    "INSERT INTO devices (user_id, name, token_hash, local, created_at) \
                     VALUES (1, 'X', {token_hash}, {local}, 0)"
                ),
                [],
            )
        };
        assert!(insert("zeroblob(31)", 0).is_err(), "a hash is 32 bytes");
        assert!(insert("NULL", 0).is_err(), "a paired device has a token");
        assert!(
            insert("zeroblob(32)", 1).is_err(),
            "the local device has none"
        );
        assert!(insert("NULL", 1).is_err(), "there is one local device");
        insert("zeroblob(32)", 0).unwrap();
        assert!(insert("zeroblob(32)", 0).is_err(), "one device per token");
        for sql in [
            "UPDATE devices SET local = 0, token_hash = randomblob(32) WHERE local = 1",
            "UPDATE devices SET user_id = 2 WHERE local = 1",
        ] {
            let error = connection.execute(sql, []).unwrap_err();
            assert!(error.to_string().contains("local device"), "{sql}: {error}");
        }
    }
}
