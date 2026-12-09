//! Uploads in the database (docs/design/server.md). The queries run inside
//! `Database::read` and `Database::write`; the bytes are the store's
//! ([`super::Uploads`]).

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::UploadId;

/// How long an upload lasts after its last bytes: 24 hours.
pub const LIFETIME_MS: i64 = 24 * 60 * 60 * 1000;

/// An upload's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: UploadId,
    pub user_id: i64,
    pub length: i64,
    /// The `Upload-Metadata` header as received.
    pub metadata: String,
    pub created_at: i64,
    pub expires_at: i64,
}

/// Adds an upload of `length` bytes for `user`, to expire [`LIFETIME_MS`] after `now`.
pub fn insert(
    tx: &Transaction<'_>,
    id: &UploadId,
    user: i64,
    length: i64,
    metadata: &str,
    now: i64,
) -> rusqlite::Result<Row> {
    let expires_at = now.saturating_add(LIFETIME_MS);
    tx.execute(
        "INSERT INTO uploads (id, user_id, length, metadata, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id.as_str(), user, length, metadata, now, expires_at],
    )?;
    Ok(Row {
        id: id.clone(),
        user_id: user,
        length,
        metadata: metadata.to_owned(),
        created_at: now,
        expires_at,
    })
}

/// The upload `id`, if `user` made it. Another user's is none.
pub fn find(connection: &Connection, user: i64, id: &UploadId) -> rusqlite::Result<Option<Row>> {
    connection
        .query_row(
            "SELECT length, metadata, created_at, expires_at FROM uploads
             WHERE id = ?1 AND user_id = ?2",
            params![id.as_str(), user],
            |row| {
                Ok(Row {
                    id: id.clone(),
                    user_id: user,
                    length: row.get(0)?,
                    metadata: row.get(1)?,
                    created_at: row.get(2)?,
                    expires_at: row.get(3)?,
                })
            },
        )
        .optional()
}

/// Moves an upload's expiry.
pub fn set_expiry(tx: &Transaction<'_>, id: &UploadId, expires_at: i64) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE uploads SET expires_at = ?1 WHERE id = ?2",
        params![expires_at, id.as_str()],
    )?;
    Ok(())
}

/// Removes `user`'s upload `id`; whether it was there.
pub fn delete(tx: &Transaction<'_>, user: i64, id: &UploadId) -> rusqlite::Result<bool> {
    let removed = tx.execute(
        "DELETE FROM uploads WHERE id = ?1 AND user_id = ?2",
        params![id.as_str(), user],
    )?;
    Ok(removed > 0)
}

/// The uploads whose time is `now` or past.
pub fn expired(connection: &Connection, now: i64) -> rusqlite::Result<Vec<UploadId>> {
    let mut statement = connection.prepare("SELECT id FROM uploads WHERE expires_at <= ?1")?;
    let ids = statement
        .query_map([now], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids.iter().filter_map(|id| UploadId::parse(id)).collect())
}

/// Removes the row of `id`, whoever it belongs to.
pub fn delete_any(tx: &Transaction<'_>, id: &UploadId) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM uploads WHERE id = ?1", [id.as_str()])?;
    Ok(())
}

/// Whether a row names `id`, whoever it belongs to.
pub fn exists(connection: &Connection, id: &UploadId) -> rusqlite::Result<bool> {
    connection
        .query_row("SELECT 1 FROM uploads WHERE id = ?1", [id.as_str()], |_| {
            Ok(())
        })
        .optional()
        .map(|found| found.is_some())
}
