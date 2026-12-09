//! Starts the service. All settings come from the environment or the secrets file (README).
use iskra_ai_plus::{signin::LogMailer, AppState, Config};

#[tokio::main]
async fn main() {
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => return eprintln!("iskra-ai-plus: {e}"),
    };
    let bind = std::env::var("ISKRA_PLUS_BIND").unwrap_or_else(|_| "127.0.0.1:8787".into());
    let names: Vec<_> = cfg.upstreams.list().iter().map(|u| u.name).collect();
    eprintln!("iskra-ai-plus: listening on {bind}; upstreams: {names:?}; eu: {}", cfg.eu());
    let state = match AppState::new(cfg, Box::new(LogMailer), Box::new(|l| eprintln!("{l}"))) {
        Ok(s) => std::sync::Arc::new(s),
        Err(e) => return eprintln!("iskra-ai-plus: data folder: {e}"),
    };
    let listener = match tokio::net::TcpListener::bind(&bind).await {
        Ok(l) => l,
        Err(e) => return eprintln!("iskra-ai-plus: {bind}: {e}"),
    };
    let _ = axum::serve(listener, iskra_ai_plus::router(state)).await;
}
