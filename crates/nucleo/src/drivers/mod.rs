//! Um driver por banco. Todos implementam `banco::Driver`.

pub mod mysql;
pub mod oracle;
pub mod postgres;
pub mod sqlite;
pub mod sqlserver;
