use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tracing_subscriber::EnvFilter;

use mun_delegate_management::config::AppConfig;
use mun_delegate_management::db::init_database;
use mun_delegate_management::{build_router, AppState};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("mun_delegate_management=info,tower_http=info")),
        )
        .init();

    let config = AppConfig::from_env();
    std::fs::create_dir_all(&config.upload_dir)?;

    let conn = init_database(&config.database_path, config.seed_demo_data)
        .map_err(|e| format!("Failed to initialize SQLite database: {}", e.message))?;

    let addr: SocketAddr = format!("{}:{}", config.host, config.port).parse()?;
    let state = Arc::new(AppState {
        db: Mutex::new(conn),
        config,
    });

    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("MUN Delegate Management System listening on http://{}", addr);
    axum::serve(listener, app).await?;
    Ok(())
}
