//! Custom fields: defining them, listing them, changing and deleting them.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hoard_api::{ApiError, Field, FieldChange, FieldId, NewField};

use super::extract::{Body, Params};
use super::{ApiFailure, AppState};
use crate::accounts::now;
use crate::auth::Principal;
use crate::fields::{self, Error};

/// Every custom field, by lowercase name, with its key, type and choices.
#[utoipa::path(
    get,
    path = "/fields",
    operation_id = "list_fields",
    tag = "fields",
    security(("device" = ["view"])),
    responses(
        (status = 200, description = "The fields", body = Vec<Field>),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn list(State(state): State<AppState>) -> Result<Json<Vec<Field>>, ApiFailure> {
    let fields = state.database.read(fields::list).await?;
    Ok(Json(fields))
}

/// Defines a field: a key, a name and a type, and for a single choice its choices.
#[utoipa::path(
    post,
    path = "/fields",
    operation_id = "define_field",
    tag = "fields",
    security(("device" = ["define_fields"])),
    request_body = NewField,
    responses(
        (status = 201, description = "The field", body = Field),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn define(
    State(state): State<AppState>,
    principal: Principal,
    Body(new): Body<NewField>,
) -> Result<(StatusCode, Json<Field>), ApiFailure> {
    let device = Some(principal.device.id);
    let field = state
        .write_and_publish(
            move |tx| {
                let id = fields::define(tx, &new, now())?;
                fields::find(tx, id)?.ok_or(Error::NotFound)
            },
            move |events, _| events.fields_changed(device),
        )
        .await?;
    Ok((StatusCode::CREATED, Json(field)))
}

/// Renames a field, changes its key, changes its type while no item has a value for it
/// (`in_use` otherwise), and adds, renames and removes choices, all or none. Choices are
/// removed, renamed, then added, then the name, the key and the type change. Renaming a
/// choice changes what every item using it reads; removing one an item uses is `in_use`.
#[utoipa::path(
    patch,
    path = "/fields/{id}",
    operation_id = "change_field",
    tag = "fields",
    security(("device" = ["define_fields"])),
    params(("id" = FieldId, Path, description = "The field")),
    request_body = FieldChange,
    responses(
        (status = 200, description = "The field", body = Field),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn change(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<FieldId>,
    Body(change): Body<FieldChange>,
) -> Result<Json<Field>, ApiFailure> {
    let device = Some(principal.device.id);
    let (field, _) = state
        .write_and_publish(
            move |tx| {
                let rewrote = fields::change(tx, id, &change)?;
                let field = fields::find(tx, id)?.ok_or(Error::NotFound)?;
                Ok::<_, Error>((field, rewrote))
            },
            move |events, (_, rewrote)| {
                events.fields_changed(device);
                if *rewrote {
                    events.collections_changed(device);
                }
            },
        )
        .await?;
    Ok(Json(field))
}

/// Deletes a field and every item's value for it.
#[utoipa::path(
    delete,
    path = "/fields/{id}",
    operation_id = "delete_field",
    tag = "fields",
    security(("device" = ["define_fields"])),
    params(("id" = FieldId, Path, description = "The field")),
    responses(
        (status = 204, description = "The field is deleted"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn remove(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<FieldId>,
) -> Result<StatusCode, ApiFailure> {
    let device = Some(principal.device.id);
    state
        .write_and_publish(
            move |tx| fields::delete(tx, id),
            move |events, _| events.fields_changed(device),
        )
        .await
        .map_err(|error: Error| ApiFailure::from(error))?;
    Ok(StatusCode::NO_CONTENT)
}
