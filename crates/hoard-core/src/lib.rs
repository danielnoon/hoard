//! The Hoard client core: API client, view-models and the bindings surface.

uniffi::setup_scaffolding!();

pub mod addresses;
pub mod api;
mod backoff;
pub mod events;
mod filestore;
pub mod grid;
pub mod http;
mod kept;
pub mod libraries;
pub mod listener;
pub mod pairing;
pub mod query;
mod route;
pub mod runtime;
pub mod secrets;
pub mod sharing;
pub mod shell;
mod states;
pub mod upload_queue;
pub mod uploads;
pub mod viewer;
