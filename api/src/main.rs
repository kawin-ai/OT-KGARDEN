//! KG OT API (Rust) — ระบบใหม่ที่จะมาแทน server/ (Node) ของระบบเดิม
mod admin;
mod auth;
mod error;
mod i18n;
mod importer;
mod line;
mod ot;
mod otcalc;
mod reports;
mod review;
mod routes;
mod state;
#[cfg(test)]
mod tests;
mod webhook;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use sqlx::postgres::PgPoolOptions;

use state::{AppState, Config};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();
    let url = env::var("DATABASE_URL").map_err(|_| anyhow::anyhow!("ต้องตั้ง DATABASE_URL"))?;
    let db = PgPoolOptions::new().max_connections(10).connect(&url).await?;
    sqlx::migrate!("./migrations").run(&db).await?;

    let state = AppState {
        db,
        cfg: Arc::new(Config::from_env()),
        http: reqwest::Client::builder().timeout(Duration::from_secs(15)).build()?,
        data_dir: PathBuf::from(env::var("OT_DATA_DIR").unwrap_or_else(|_| "data".into())),
    };
    tokio::fs::create_dir_all(&state.data_dir).await?;
    tokio::spawn(line::run_link_pushes(state.clone()));
    let app = routes::router(state);

    let port: u16 = env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8096);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    tracing::info!("kg-ot-api listening on {addr} (tz {})", otcalc::TZ);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
