//! Uploads in the database (docs/design/server.md). The queries run inside
//! `Database::read` and `Database::write`; the bytes are the store's
//! ([`super::Uploads`]).

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::UploadId;
use crate::blobs::BlobId;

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
    /// The blob this upload's file was adopted into, if a commit already adopted it.
    pub blob_id: Option<BlobId>,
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
        blob_id: None,
    })
}

/// The upload `id`, if `user` made it. Another user's is none.
pub fn find(connection: &Connection, user: i64, id: &UploadId) -> rusqlite::Result<Option<Row>> {
    connection
        .query_row(
            "SELECT length, metadata, created_at, expires_at, blob_id FROM uploads
             WHERE id = ?1 AND user_id = ?2",
            params![id.as_str(), user],
            |row| {
                let blob_id: Option<String> = row.get(4)?;
                let blob_id = blob_id
                    .map(|text| {
                        text.parse::<BlobId>().map_err(|error| {
                            rusqlite::Error::FromSqlConversionFailure(
                                4,
                                rusqlite::types::Type::Text,
                                Box::new(error),
                            )
                        })
                    })
                    .transpose()?;
                Ok(Row {
                    id: id.clone(),
                    user_id: user,
                    length: row.get(0)?,
                    metadata: row.get(1)?,
                    created_at: row.get(2)?,
                    expires_at: row.get(3)?,
                    blob_id,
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

/// Records the blob an upload's file was adopted into.
pub fn set_blob(tx: &Transaction<'_>, id: &UploadId, blob: &BlobId) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE uploads SET blob_id = ?1 WHERE id = ?2",
        params![blob.to_string(), id.as_str()],
    )?;
    Ok(())
}

/// Removes `user`'s upload `id`; whether it was there. If the upload had an adopted blob
/// that no version, attachment, or upload refers to any more, removes its `blobs` row too.
pub fn delete(tx: &Transaction<'_>, user: i64, id: &UploadId) -> rusqlite::Result<bool> {
    let removed: Option<Option<String>> = tx
        .query_row(
            "DELETE FROM uploads WHERE id = ?1 AND user_id = ?2 RETURNING blob_id",
            params![id.as_str(), user],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(Some(blob)) = &removed {
        delete_unreferenced_blob(tx, blob)?;
    }
    Ok(removed.is_some())
}

/// The uploads whose time is `now` or past.
pub fn expired(connection: &Connection, now: i64) -> rusqlite::Result<Vec<UploadId>> {
    let mut statement = connection.prepare("SELECT id FROM uploads WHERE expires_at <= ?1")?;
    let ids = statement
        .query_map([now], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids.iter().filter_map(|id| UploadId::parse(id)).collect())
}

/// Removes the row of `id`, whoever it belongs to, cleaning up an unreferenced `blobs` row
/// if it carried a `blob_id`.
pub fn delete_any(tx: &Transaction<'_>, id: &UploadId) -> rusqlite::Result<()> {
    let removed: Option<Option<String>> = tx
        .query_row(
            "DELETE FROM uploads WHERE id = ?1 RETURNING blob_id",
            [id.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(Some(blob)) = removed {
        delete_unreferenced_blob(tx, &blob)?;
    }
    Ok(())
}

/// Removes every upload belonging to `user`, cleaning up any `blobs` row left unreferenced
/// by `versions`, `attachments`, and `uploads`.
pub fn delete_for_user(tx: &Transaction<'_>, user: i64) -> rusqlite::Result<()> {
    let blobs: Vec<String> = {
        let mut statement =
            tx.prepare("DELETE FROM uploads WHERE user_id = ?1 RETURNING blob_id")?;
        let rows = statement.query_map([user], |row| row.get::<_, Option<String>>(0))?;
        rows.filter_map(|row| row.transpose())
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for blob in blobs {
        delete_unreferenced_blob(tx, &blob)?;
    }
    Ok(())
}

fn delete_unreferenced_blob(tx: &Transaction<'_>, blob: &str) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM blobs WHERE id = ?1 \
         AND NOT EXISTS (SELECT 1 FROM versions WHERE blob_id = ?1) \
         AND NOT EXISTS (SELECT 1 FROM attachments WHERE blob_id = ?1) \
         AND NOT EXISTS (SELECT 1 FROM uploads WHERE blob_id = ?1)",
        [blob],
    )?;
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
