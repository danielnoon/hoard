//! Pairing: making invites and add-a-device codes, reading and using a code, and the
//! maker's view of their codes (docs/design/auth.md).
//!
//! A code travels only in a request body, never in a path, so that no log of paths holds
//! one. The two endpoints a new device calls carry no credential.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hoard_api::{
    ApiError, CodeContents, CodeMade, CodeRequest, CodeState, ErrorCode, InviteRequest,
    PairedDevice, UseCode,
};

use super::extract::{Body, Params};
use super::{ApiFailure, AppState};
use crate::accounts::{self, Error, codes};
use crate::auth::{Code, Principal};

/// The addresses the network listener reports, which a link carries; or the failure when
/// there is none.
fn addresses(state: &AppState) -> Result<Vec<String>, ApiFailure> {
    let sharing = state.sharing.state();
    if sharing.addresses.is_empty() {
        return Err(not_sharing(sharing.on));
    }
    Ok(sharing.addresses)
}

/// `not_sharing`, saying which case it is: the listener is closed, or it is open and the
/// machine reports no address to reach it at.
fn not_sharing(listener_open: bool) -> ApiFailure {
    ApiFailure::new(
        ErrorCode::NotSharing,
        if listener_open {
            "the network listener is open, but this machine reports no address to reach \
             it at (no network route was found), so a link would have no address"
        } else {
            "the network listener is closed, so a link would have no address; start the \
             server without --local-only, or turn sharing on"
        },
    )
}

/// The link a QR code holds: `hoard://pair?to=<address, percent-encoded>&code=<code>`,
/// with one `to` for each address, in order.
fn link(addresses: &[String], code: &Code) -> String {
    let to: String = addresses
        .iter()
        .map(|address| format!("to={}&", percent_encode(address)))
        .collect();
    format!("hoard://pair?{to}code={code}")
}

/// Escapes every byte outside RFC 3986's unreserved set.
fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// Reads a code from a request's text, or fails as the request being invalid.
fn parse(text: &str) -> Result<Code, ApiFailure> {
    Code::parse(text).ok_or_else(|| {
        ApiFailure::new(
            ErrorCode::InvalidRequest,
            "a code is 32 hexadecimal characters",
        )
    })
}

fn made(row: codes::CodeRow, code: &Code, addresses: &[String]) -> Json<CodeMade> {
    Json(CodeMade {
        id: row.id,
        code: code.to_string(),
        link: link(addresses, code),
        expires_at: row.expires_at,
    })
}

/// Makes an invite for a new user, valid for 24 hours. The code is shown only in this
/// answer. The network listener must be open, since the link carries its addresses.
#[utoipa::path(
    post,
    path = "/invites",
    tag = "pairing",
    security(("device" = ["administer"])),
    request_body = InviteRequest,
    responses(
        (status = 200, description = "The invite", body = CodeMade),
        (status = "default", description = "The request failed; `name_taken` when another user has the name, `not_sharing` when the network listener is closed, or open with no address to report", body = ApiError),
    ),
)]
pub async fn invite(
    State(state): State<AppState>,
    principal: Principal,
    Body(request): Body<InviteRequest>,
) -> Result<Json<CodeMade>, ApiFailure> {
    let addresses = addresses(&state)?;
    let maker = principal.user.id;
    let (row, code) = state
        .database
        .write(move |tx| {
            codes::make_invite(tx, maker, &request.name, request.role, accounts::now())
        })
        .await?;
    Ok(made(row, &code, &addresses))
}

/// Makes a code that adds a device to the asking user, valid for 10 minutes. The code is
/// shown only in this answer. The network listener must be open.
#[utoipa::path(
    post,
    path = "/me/codes",
    tag = "pairing",
    security(("device" = ["own_account"])),
    responses(
        (status = 200, description = "The add-a-device code", body = CodeMade),
        (status = "default", description = "The request failed; `not_sharing` when the network listener is closed, or open with no address to report", body = ApiError),
    ),
)]
pub async fn for_device(
    State(state): State<AppState>,
    principal: Principal,
) -> Result<Json<CodeMade>, ApiFailure> {
    let addresses = addresses(&state)?;
    let user = principal.user.id;
    let (row, code) = state
        .database
        .write(move |tx| codes::make_for_device(tx, user, accounts::now()))
        .await?;
    Ok(made(row, &code, &addresses))
}

/// What a code carries, without using it: the library's name, the user the device would
/// belong to and their role. No credential is needed, since the new device has none.
#[utoipa::path(
    post,
    path = "/codes/read",
    tag = "pairing",
    security(()),
    request_body = CodeRequest,
    responses(
        (status = 200, description = "What the code carries", body = CodeContents),
        (status = "default", description = "The request failed; `not_found`, `code_used` or `code_expired` for a code that cannot be used", body = ApiError),
    ),
)]
pub async fn read(
    State(state): State<AppState>,
    Body(request): Body<CodeRequest>,
) -> Result<Json<CodeContents>, ApiFailure> {
    let code = parse(&request.code)?;
    let library_name = state.library_name.clone();
    let contents = state
        .database
        .read(move |connection| codes::read(connection, &code, &library_name, accounts::now()))
        .await?;
    Ok(Json(contents))
}

/// Uses a code once: makes the invited user, for an invite, and a device with its token,
/// which is shown only in this answer. No credential is needed.
#[utoipa::path(
    post,
    path = "/codes/use",
    tag = "pairing",
    security(()),
    request_body = UseCode,
    responses(
        (status = 200, description = "The new device and its token", body = PairedDevice),
        (status = "default", description = "The request failed, and the code is as it was; `not_found`, `code_used` or `code_expired` for a code that cannot be used, `name_taken` for an invite whose name another user has taken since", body = ApiError),
    ),
)]
pub async fn use_code(
    State(state): State<AppState>,
    Body(request): Body<UseCode>,
) -> Result<Json<PairedDevice>, ApiFailure> {
    let code = parse(&request.code)?;
    let (user, device, token, _) = state
        .write_and_publish(
            move |tx| codes::use_code(tx, &code, &request.device_name, accounts::now()),
            |events, (_, device, _, used): &(_, _, _, codes::Used)| {
                events.code_used(used.maker, used.code, device.name.clone())
            },
        )
        .await?;
    Ok(Json(PairedDevice {
        token: token.to_string(),
        user,
        device,
        library_name: state.library_name.to_string(),
    }))
}

/// Where a code the asking user made stands: waiting, used (when, and by which device's
/// name) or expired. Another user's code is not found.
#[utoipa::path(
    get,
    path = "/codes/{id}",
    operation_id = "code_state",
    tag = "pairing",
    security(("device" = ["own_account"])),
    params(("id" = i64, Path, description = "The code")),
    responses(
        (status = 200, description = "The code's state", body = CodeState),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn state(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<i64>,
) -> Result<Json<CodeState>, ApiFailure> {
    let maker = principal.user.id;
    let found = state
        .database
        .read(move |connection| codes::state(connection, maker, id, accounts::now()))
        .await?;
    Ok(Json(found))
}

/// Withdraws an unused code the asking user made; read and use then find nothing. A code
/// that was used stays as the record of it, and answers `code_used`. Another user's code
/// is not found.
#[utoipa::path(
    delete,
    path = "/codes/{id}",
    tag = "pairing",
    security(("device" = ["own_account"])),
    params(("id" = i64, Path, description = "The code")),
    responses(
        (status = 204, description = "The code is withdrawn"),
        (status = "default", description = "The request failed", body = ApiError),
    ),
)]
pub async fn withdraw(
    State(state): State<AppState>,
    principal: Principal,
    Params(id): Params<i64>,
) -> Result<StatusCode, ApiFailure> {
    let maker = principal.user.id;
    state
        .database
        .write(move |tx| -> Result<(), Error> { codes::withdraw(tx, maker, id) })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_sharing_says_which_case_it_is() {
        let message = |open| format!("{:?}", not_sharing(open));
        assert!(message(false).contains("is closed"), "{}", message(false));
        assert!(message(true).contains("is open"), "{}", message(true));
        assert!(message(true).contains("no address"), "{}", message(true));
    }

    #[test]
    fn a_link_escapes_each_address_and_carries_the_code() {
        let code = Code::parse(&"ab".repeat(16)).unwrap();
        assert_eq!(
            link(
                &["http://100.64.0.1:4673", "http://10.0.0.5:4673"].map(str::to_owned),
                &code
            ),
            format!(
                "hoard://pair?to=http%3A%2F%2F100.64.0.1%3A4673\
                 &to=http%3A%2F%2F10.0.0.5%3A4673&code={}",
                "ab".repeat(16)
            )
        );
    }

    #[test]
    fn only_unreserved_bytes_are_left_as_they_are() {
        assert_eq!(percent_encode("aZ09-._~"), "aZ09-._~");
        assert_eq!(percent_encode(" /?#&=é"), "%20%2F%3F%23%26%3D%C3%A9");
    }
}
