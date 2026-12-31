pub mod db;
pub mod dto;
pub mod entities;
pub mod error;
pub mod mcp;
pub mod routes;
pub mod services;
pub mod urls;

use sea_orm::DatabaseConnection;

#[derive(Clone)]
pub struct AppState {
    pub db: DatabaseConnection,
}
