//! Shared D-Bus connections driven by GPUI's [`BackgroundExecutor`].
//!
//! By default `zbus::Connection` spawns a dedicated `"zbus::Connection"` OS thread per
//! connection (`internal_executor(true)`). Building shared session and system connections
//! with `internal_executor(false)` and ticking them on GPUI's background executor removes
//! those extra threads and avoids opening duplicate D-Bus sockets for portal settings,
//! idle-sleep inhibition, power-mode monitoring, and sleep/wake listeners.

use std::sync::OnceLock;

use ashpd::zbus::{self, Connection, connection::Builder};
use gpui::BackgroundExecutor;

static SESSION_BUS: OnceLock<smol::lock::Mutex<Option<Connection>>> = OnceLock::new();
static SYSTEM_BUS: OnceLock<smol::lock::Mutex<Option<Connection>>> = OnceLock::new();

pub(crate) async fn session_connection(executor: &BackgroundExecutor) -> zbus::Result<Connection> {
    let slot = SESSION_BUS.get_or_init(|| smol::lock::Mutex::new(None));
    let mut guard = slot.lock().await;
    if let Some(conn) = guard.as_ref() {
        return Ok(conn.clone());
    }
    let conn = Builder::session()?.internal_executor(false).build().await?;
    spawn_driver(&conn, executor);
    *guard = Some(conn.clone());
    Ok(conn)
}

pub(crate) async fn system_connection(executor: &BackgroundExecutor) -> zbus::Result<Connection> {
    let slot = SYSTEM_BUS.get_or_init(|| smol::lock::Mutex::new(None));
    let mut guard = slot.lock().await;
    if let Some(conn) = guard.as_ref() {
        return Ok(conn.clone());
    }
    let conn = Builder::system()?.internal_executor(false).build().await?;
    spawn_driver(&conn, executor);
    *guard = Some(conn.clone());
    Ok(conn)
}

fn spawn_driver(conn: &Connection, executor: &BackgroundExecutor) {
    let tick_conn = conn.clone();
    executor
        .spawn(async move {
            loop {
                tick_conn.executor().tick().await;
            }
        })
        .detach();
}
