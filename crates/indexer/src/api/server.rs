use std::{future::IntoFuture, sync::Arc};

use axum::Router;
use sqlx::PgPool;
use tokio::net::TcpListener;

use tower_http::request_id::{self, MakeRequestUuid, RequestId};
use tower_http::trace::TraceLayer;

use crate::api::assets;
use crate::api::borrowers;
use crate::api::events::{self, EventBus, run_indexer_events_listener};
use crate::api::factories;
use crate::api::health;
use crate::api::lenders;
use crate::api::offers;
use crate::api::openapi;
use crate::api::state::AppState;
use crate::api::vaults;

pub async fn run_server(listener: TcpListener, db_pool: PgPool) {
    let events = EventBus::new();
    let events_listener = run_indexer_events_listener(db_pool.clone(), events.clone());

    let state = Arc::new(AppState {
        db: db_pool,
        events,
    });

    let app = Router::new()
        .merge(health::routes())
        .merge(events::routes())
        .merge(borrowers::routes())
        .merge(lenders::routes())
        .merge(factories::routes())
        .merge(offers::routes())
        .merge(assets::routes())
        .merge(vaults::routes());

    #[cfg(feature = "swagger-ui")]
    let app = app.merge(openapi::swagger_routes());

    let app = app
        .with_state(state)
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &axum::http::Request<_>| {
                let request_id = request
                    .extensions()
                    .get::<RequestId>()
                    .map(|id| id.header_value().to_str().unwrap_or("default"))
                    .unwrap_or("unknown");

                tracing::info_span!(
                    "http_request",
                    %request_id,
                    method = %request.method(),
                    uri = %request.uri()
                )
            }),
        )
        .layer(request_id::PropagateRequestIdLayer::x_request_id())
        .layer(request_id::SetRequestIdLayer::x_request_id(MakeRequestUuid));

    // The events listener runs as part of the server, so stopping the server also releases
    // the connection the listener holds.
    tokio::select! {
        result = axum::serve(listener, app).into_future() => result.unwrap(),
        () = events_listener => {}
    }
}
