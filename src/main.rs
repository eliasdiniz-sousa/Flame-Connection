#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use flame_connect::core;
mod ui;

fn main() -> anyhow::Result<()> {
    // Compact 2-worker Tokio runtime keeps RAM & CPU usage tiny while gaming.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("flame-net")
        .enable_all()
        .build()?;

    let handle = runtime.handle().clone();
    ui::launch_gui(handle)?;
    Ok(())
}
