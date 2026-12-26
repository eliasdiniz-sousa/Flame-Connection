use std::net::Ipv4Addr;
use std::path::PathBuf;

use eframe::egui::{
    self, Align, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};

use crate::core::state::{format_bytes, FileTransferStatus, RoomSnapshot, SharedFileInfo};
use crate::ui::icons::{paint_icon, Icon};
use crate::ui::theme::{self, ResolvedTheme};
use crate::ui::widgets::{
    badge_pill, file_ext_badge, icon_button, pill_button, progress_bar, section_header, PillVariant,
};

#[derive(Debug, Clone)]
pub enum FilesAction {
    PickAndShare,
    Download(u64),
    OpenFolder(PathBuf),
}

/// Renders the dedicated Document Sharing panel inside the Room Dashboard.
pub fn render_files_panel(
    ui: &mut Ui,
    t: &ResolvedTheme,
    snap: &RoomSnapshot,
    max_file_mib: u32,
) -> Option<FilesAction> {
    let mut action = None;

    ui.horizontal(|ui| {
        section_header(
            ui,
            t,
            Icon::File,
            "Documentos",
            (!snap.shared_files.is_empty()).then_some(snap.shared_files.len()),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if pill_button(
                ui,
                t,
                Some(Icon::Upload),
                "Enviar",
                PillVariant::Secondary,
                None,
                26.0,
            )
            .on_hover_text(format!(
                "Escolher documento para compartilhar (até {max_file_mib} MiB)"
            ))
            .clicked()
            {
                action = Some(FilesAction::PickAndShare);
            }
        });
    });

    ui.add_space(8.0);

    if snap.shared_files.is_empty() {
        let resp = Frame::new()
            .fill(t.bg_input)
            .stroke(Stroke::new(1.0, t.border_subtle))
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .inner_margin(Margin::symmetric(14, 16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    paint_icon(ui.painter(), r, Icon::Upload, t.text_muted);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Arraste um arquivo aqui ou clique em Enviar")
                            .size(12.5)
                            .color(t.text_secondary),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Download sob demanda • Até {max_file_mib} MiB • BLAKE3"
                        ))
                        .size(10.5)
                        .color(t.text_muted),
                    );
                });
            })
            .response;
        if resp.clicked() {
            action = Some(FilesAction::PickAndShare);
        }
        return action;
    }

    let self_ip = snap.virtual_ip.unwrap_or(Ipv4Addr::UNSPECIFIED);

    egui::ScrollArea::vertical()
        .id_salt("room_shared_files")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for file in snap.shared_files.iter().rev() {
                let is_own = file.owner_ip == self_ip;
                if let Some(a) = render_file_row(ui, t, file, is_own) {
                    action = Some(a);
                }
                ui.add_space(6.0);
            }
        });

    action
}

fn render_file_row(
    ui: &mut Ui,
    t: &ResolvedTheme,
    file: &SharedFileInfo,
    is_own: bool,
) -> Option<FilesAction> {
    let mut action = None;

    Frame::new()
        .fill(t.bg_elevated)
        .stroke(Stroke::new(1.0, t.border_subtle))
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                file_ext_badge(ui, t, &file.file_name);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(
                        egui::Label::new(
                            RichText::new(&file.file_name)
                                .size(12.5)
                                .strong()
                                .color(t.text_primary),
                        )
                        .truncate(),
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(
                            RichText::new(format_bytes(file.size_bytes))
                                .monospace()
                                .size(10.5)
                                .color(t.text_secondary),
                        );
                        ui.label(RichText::new("•").size(10.5).color(t.text_muted));
                        let owner_label = if is_own {
                            "Você".to_string()
                        } else {
                            file.owner_name.clone()
                        };
                        ui.label(RichText::new(owner_label).size(10.5).color(t.text_muted));
                        if !file.blake3_short.is_empty() && ui.available_width() > 140.0 {
                            ui.label(
                                RichText::new(format!("#{}", file.blake3_short))
                                    .monospace()
                                    .size(10.0)
                                    .color(t.text_muted),
                            )
                            .on_hover_text("Hash de integridade BLAKE3");
                        }
                    });
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &file.status {
                    FileTransferStatus::Available => {
                        if pill_button(
                            ui,
                            t,
                            Some(Icon::Download),
                            "Baixar",
                            PillVariant::Primary,
                            None,
                            26.0,
                        )
                        .clicked()
                        {
                            action = Some(FilesAction::Download(file.file_id));
                        }
                    }
                    FileTransferStatus::Downloading { received_bytes } => {
                        let pct = if file.size_bytes > 0 {
                            ((*received_bytes as f64 / file.size_bytes as f64) * 100.0).min(100.0)
                        } else {
                            0.0
                        };
                        ui.label(
                            RichText::new(format!("{pct:.0}%"))
                                .monospace()
                                .size(11.0)
                                .strong()
                                .color(t.accent_hover),
                        );
                    }
                    FileTransferStatus::Completed { saved_path } => {
                        if icon_button(ui, t, Icon::Folder, t.text_secondary, "Abrir pasta")
                            .clicked()
                        {
                            action = Some(FilesAction::OpenFolder(saved_path.clone()));
                        }
                        let (label, fg, bg) = if is_own {
                            ("Enviado", t.text_secondary, t.bg_surface)
                        } else {
                            ("BLAKE3 OK", t.success, t.success_bg)
                        };
                        badge_pill(ui, label, fg, bg);
                    }
                    FileTransferStatus::Failed(err) => {
                        if pill_button(
                            ui,
                            t,
                            Some(Icon::Download),
                            "Tentar",
                            PillVariant::Danger,
                            None,
                            24.0,
                        )
                        .on_hover_text(err)
                        .clicked()
                        {
                            action = Some(FilesAction::Download(file.file_id));
                        }
                    }
                });
            });

            if let FileTransferStatus::Downloading { received_bytes } = &file.status {
                ui.add_space(6.0);
                let frac = if file.size_bytes > 0 {
                    (*received_bytes as f32 / file.size_bytes as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                progress_bar(ui, t, frac, t.accent_hover);
            }
        });

    action
}

/// Compact inline attachment card rendered directly inside a Chat message.
pub fn render_inline_attachment(
    ui: &mut Ui,
    t: &ResolvedTheme,
    file: &SharedFileInfo,
    is_own: bool,
) -> Option<FilesAction> {
    let mut action = None;

    let frame = Frame::new()
        .fill(t.bg_input)
        .stroke(Stroke::new(1.0, t.border_highlight))
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(340.0));
            ui.horizontal(|ui| {
                file_ext_badge(ui, t, &file.file_name);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add(
                        egui::Label::new(
                            RichText::new(&file.file_name)
                                .size(12.0)
                                .strong()
                                .color(t.text_primary),
                        )
                        .truncate(),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{} • #{}",
                            format_bytes(file.size_bytes),
                            file.blake3_short
                        ))
                        .monospace()
                        .size(10.0)
                        .color(t.text_muted),
                    );
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &file.status {
                    FileTransferStatus::Available => {
                        if pill_button(
                            ui,
                            t,
                            Some(Icon::Download),
                            "Baixar",
                            PillVariant::Secondary,
                            None,
                            24.0,
                        )
                        .clicked()
                        {
                            action = Some(FilesAction::Download(file.file_id));
                        }
                    }
                    FileTransferStatus::Downloading { received_bytes } => {
                        let pct = if file.size_bytes > 0 {
                            ((*received_bytes as f64 / file.size_bytes as f64) * 100.0).min(100.0)
                        } else {
                            0.0
                        };
                        ui.label(
                            RichText::new(format!("{pct:.0}%"))
                                .monospace()
                                .size(10.5)
                                .color(t.accent_hover),
                        );
                    }
                    FileTransferStatus::Completed { saved_path } => {
                        if pill_button(
                            ui,
                            t,
                            Some(Icon::Folder),
                            if is_own { "Pasta" } else { "Abrir" },
                            PillVariant::Success,
                            None,
                            24.0,
                        )
                        .clicked()
                        {
                            action = Some(FilesAction::OpenFolder(saved_path.clone()));
                        }
                    }
                    FileTransferStatus::Failed(err) => {
                        if pill_button(
                            ui,
                            t,
                            Some(Icon::Download),
                            "Erro",
                            PillVariant::Danger,
                            None,
                            24.0,
                        )
                        .on_hover_text(err)
                        .clicked()
                        {
                            action = Some(FilesAction::Download(file.file_id));
                        }
                    }
                });
            });

            if let FileTransferStatus::Downloading { received_bytes } = &file.status {
                ui.add_space(5.0);
                let frac = if file.size_bytes > 0 {
                    (*received_bytes as f32 / file.size_bytes as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                progress_bar(ui, t, frac, t.accent_hover);
            }
        });

    let r = frame.response.rect;
    ui.painter().rect_stroke(
        r,
        CornerRadius::same(theme::RADIUS_SM),
        Stroke::new(1.0, t.accent_border),
        StrokeKind::Inside,
    );

    action
}
