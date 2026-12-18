pub mod api;

use std::net::SocketAddr;

use anyhow::Result;
use tokio::net::TcpListener;
use tower_http::trace::TraceLayer;

pub use api::{AppState, UrlOpenCallback, build_router};

/// Binds and starts the Axum HTTP server, returning the bound address and serve future.
pub async fn bind_server(
    state: AppState,
    bind_addr: SocketAddr,
) -> Result<(SocketAddr, impl std::future::Future<Output = Result<()>>)> {
    let router = build_router(state).layer(TraceLayer::new_for_http());
    let listener = TcpListener::bind(bind_addr).await?;
    let local_addr = listener.local_addr()?;
    let fut = async move {
        axum::serve(listener, router).await?;
        Ok(())
    };
    Ok((local_addr, fut))
}
