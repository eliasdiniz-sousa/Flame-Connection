pub mod app;
pub mod chat_panel;
pub mod files_panel;
pub mod icons;
pub mod layout;
pub mod logo;
pub mod settings_panel;
pub mod theme;
pub mod widgets;

use anyhow::Result;
use eframe::egui;
use tokio::runtime::Handle;

use crate::core::storage::UserProfile;
use crate::ui::app::FlameApp;
use crate::ui::logo::load_window_icon;
use crate::ui::theme::{apply_flame_theme, install_system_fonts, ResolvedTheme};

pub fn launch_gui(rt: Handle) -> Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Flame Connect")
        .with_inner_size([1040.0, 680.0])
        .with_min_inner_size([340.0, 400.0]);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Flame Connect",
        options,
        Box::new(move |cc| {
            let profile = UserProfile::load();
            install_system_fonts(&cc.egui_ctx);
            let resolved = ResolvedTheme::from_settings(&profile.theme);
            apply_flame_theme(&cc.egui_ctx, &resolved);
            Ok(Box::new(FlameApp::new(rt, profile)))
        }),
    )
    .map_err(|e| anyhow::anyhow!("falha ao abrir interface gráfica: {e}"))?;

    Ok(())
}
