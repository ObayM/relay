use std::sync::Arc;

use axum::{Router, body::Bytes, http::header, routing::get};
use relay_proto::{ApiError, ClientMsg, ServerMsg};
use utoipa::{
    IntoResponses, Modify, OpenApi, ToSchema,
    openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
};

use super::AppState;

#[derive(OpenApi)]
#[openapi(
    servers((url = "/api/v1")),
    tags(
        (name = "mail", description = "Read folders, threads, messages and attachments, and search."),
        (name = "actions", description = "Archive, trash, star, move and other changes to mail."),
        (name = "compose", description = "Drafts, uploads and sending."),
        (name = "outbox", description = "Queued, scheduled and failed sends."),
        (name = "identities", description = "Sender addresses and compose settings."),
        (name = "contacts", description = "Address autocomplete."),
        (name = "push", description = "Web Push subscriptions."),
        (name = "unsubscribe", description = "Unsubscribe from mailing lists."),
        (name = "tokens", description = "The current caller and API tokens."),
        (name = "hooks", description = "Rules from hooks.toml, their runs, and test runs."),
        (name = "sorting", description = "Screener, Feed, Paper Trail and rules for new mail."),
        (name = "sync", description = "Snapshot, change log and the live WebSocket."),
    ),
    components(schemas(ClientMsg, ServerMsg)),
    modifiers(&Meta)
)]
pub struct ApiDoc;

struct Meta;

impl Modify for Meta {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        openapi.info.title = "Relay API".into();
        openapi.info.version = env!("CARGO_PKG_VERSION").into();
        openapi.info.description = Some(
            "Everything the Relay web app does goes through this API. A token has the scopes `read` (needed for every call), `write` and `send`."
                .into(),
        );
        let bearer = HttpBuilder::new()
            .scheme(HttpAuthScheme::Bearer)
            .description(Some(
                "Tokens look like `relay_...`. Create one in the app (palette, then API tokens). Browser sessions use Authelia instead.",
            ))
            .build();
        openapi.components.get_or_insert_with(Default::default).add_security_scheme("token", SecurityScheme::Http(bearer));
    }
}

// These only exist for their derives, so the fields are never read.
#[allow(dead_code)]
mod defs {
    use super::*;

    /// Raw bytes.
    #[derive(ToSchema)]
    #[schema(value_type = String, format = Binary)]
    pub struct Binary(Vec<u8>);

    /// A single file in the `file` field.
    #[derive(ToSchema)]
    pub struct UploadForm {
        #[schema(value_type = String, format = Binary)]
        file: Vec<u8>,
    }

    /// Malformed request or invalid values.
    #[derive(IntoResponses)]
    #[response(status = 400)]
    pub struct BadRequest(ApiError);

    /// Not signed in, or the token is missing, invalid or unknown.
    #[derive(IntoResponses)]
    #[response(status = 401)]
    pub struct Unauthorized(ApiError);

    /// The token lacks the scope this needs, or the action is browser-only.
    #[derive(IntoResponses)]
    #[response(status = 403)]
    pub struct Forbidden(ApiError);

    /// No such item.
    #[derive(IntoResponses)]
    #[response(status = 404)]
    pub struct NotFound(ApiError);

    /// The item is in a state that doesn't allow this, for example it was already sent.
    #[derive(IntoResponses)]
    #[response(status = 409)]
    pub struct Conflict(ApiError);

    /// The mail server could not be reached, or the data is not downloaded yet. Try again.
    #[derive(IntoResponses)]
    #[response(status = 503)]
    pub struct Unavailable(ApiError);
}

pub(super) use defs::{BadRequest, Binary, Conflict, Forbidden, NotFound, Unauthorized, Unavailable, UploadForm};

pub fn routes(spec: &utoipa::openapi::OpenApi) -> Router<Arc<AppState>> {
    let json = Bytes::from(spec.to_json().expect("openapi spec serializes"));
    Router::new()
        .route(
            "/api/docs",
            get(|| async { ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], include_str!("docs.html")) }),
        )
        .route(
            "/api/docs/docs.js",
            get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("docs.js")) }),
        )
        .route(
            "/api/docs/openapi.json",
            get(move || {
                let json = json.clone();
                async move { ([(header::CONTENT_TYPE, "application/json")], json) }
            }),
        )
}
