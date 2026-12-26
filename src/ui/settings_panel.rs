use std::path::PathBuf;

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Pos2, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};

use crate::core::storage::{ThemeMode, ThemeSettings, UserProfile};
use crate::ui::icons::Icon;
use crate::ui::layout::LayoutMode;
use crate::ui::theme::{self, ResolvedTheme};
use crate::ui::widgets::{
    badge_pill, field_label, paint_flame_accent_strip, pill_button, section_header,
    segmented_control, styled_text_input, surface_panel, PillVariant,
};

#[derive(Debug, Clone)]
pub enum SettingsAction {
    Close,
    PickDownloadDir,
    OpenDownloadDir(PathBuf),
}

struct ThemePreset {
    name: &'static str,
    accent: [u8; 3],
    bg: [u8; 3],
    surface: [u8; 3],
    base_dark: bool,
}

const PRESETS: &[ThemePreset] = &[
    ThemePreset {
        name: "Flame",
        accent: [0xff, 0x42, 0x00],
        bg: [0x0b, 0x0b, 0x0e],
        surface: [0x16, 0x17, 0x1e],
        base_dark: true,
    },
    ThemePreset {
        name: "Esmeralda",
        accent: [0x10, 0xb9, 0x81],
        bg: [0x0a, 0x0f, 0x0d],
        surface: [0x13, 0x1c, 0x19],
        base_dark: true,
    },
    ThemePreset {
        name: "Cobalto",
        accent: [0x3b, 0x82, 0xf6],
        bg: [0x0a, 0x0d, 0x14],
        surface: [0x13, 0x18, 0x24],
        base_dark: true,
    },
    ThemePreset {
        name: "Ametista",
        accent: [0xa8, 0x55, 0xf7],
        bg: [0x0e, 0x0b, 0x14],
        surface: [0x19, 0x15, 0x24],
        base_dark: true,
    },
    ThemePreset {
        name: "Mono",
        accent: [0xe4, 0xe4, 0xe7],
        bg: [0x0c, 0x0c, 0x0d],
        surface: [0x17, 0x17, 0x19],
        base_dark: true,
    },
];

pub struct SettingsOutput {
    pub changed: bool,
    pub action: Option<SettingsAction>,
}

/// Renders the full Settings view (Appearance & Theme, Network & Gaming Performance, Documents).
pub fn render_settings_panel(
    ui: &mut Ui,
    t: &ResolvedTheme,
    profile: &mut UserProfile,
    logo_tex: Option<&egui::TextureHandle>,
    in_room: bool,
    layout_mode: LayoutMode,
) -> SettingsOutput {
    let mut changed = false;
    let mut action = None;
    let compact = layout_mode.is_compact();

    // Header
    let header_resp = Frame::new()
        .fill(t.bg_surface)
        .stroke(Stroke::new(1.0, t.border_subtle))
        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
        .inner_margin(Margin::symmetric(if compact { 12 } else { 16 }, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Configurações")
                                .size(if compact { 16.5 } else { 19.0 })
                                .strong()
                                .color(t.text_primary),
                        );
                        if in_room && !layout_mode.is_mobile() {
                            badge_pill(ui, "SALA ATIVA", t.success, t.success_bg);
                        }
                    });
                    if !layout_mode.is_mobile() {
                        ui.label(
                            RichText::new(
                                "Aparência, cores do ícone, limite de banda para jogos e documentos.",
                            )
                            .size(11.5)
                            .color(t.text_secondary),
                        );
                    }
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let back_label = if in_room && !compact {
                        "Voltar para a sala"
                    } else {
                        "Voltar"
                    };
                    if pill_button(
                        ui,
                        t,
                        Some(Icon::ArrowLeft),
                        back_label,
                        PillVariant::Secondary,
                        None,
                        30.0,
                    )
                    .clicked()
                    {
                        action = Some(SettingsAction::Close);
                    }
                });
            });
        })
        .response;
    paint_flame_accent_strip(ui.painter(), header_resp.rect, t);

    ui.add_space(12.0);

    egui::ScrollArea::vertical()
        .id_salt("flame_settings_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let total_w = ui.available_width();
            let two_col = !compact && total_w >= 680.0;

            if two_col {
                let gap = 16.0;
                let left_w = ((total_w - gap) * 0.50).max(320.0);
                let right_w = (total_w - left_w - gap).max(320.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, ui.available_height()),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            render_appearance_card(ui, t, profile, logo_tex, &mut changed);
                        },
                    );
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, ui.available_height()),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            render_network_and_docs_cards(ui, t, profile, &mut changed, &mut action);
                        },
                    );
                });
            } else {
                render_appearance_card(ui, t, profile, logo_tex, &mut changed);
                ui.add_space(12.0);
                render_network_and_docs_cards(ui, t, profile, &mut changed, &mut action);
            }
        });

    SettingsOutput { changed, action }
}

fn render_appearance_card(
    ui: &mut Ui,
    t: &ResolvedTheme,
    profile: &mut UserProfile,
    logo_tex: Option<&egui::TextureHandle>,
    changed: &mut bool,
) {
    surface_panel(ui, t, |ui| {
        ui.horizontal(|ui| {
            section_header(ui, t, Icon::Palette, "Aparência & Tema", None);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if pill_button(
                    ui,
                    t,
                    Some(Icon::RotateCcw),
                    "Restaurar",
                    PillVariant::Secondary,
                    None,
                    26.0,
                )
                .on_hover_text("Restaurar tema padrão Flame Dark")
                .clicked()
                {
                    profile.theme = ThemeSettings::default();
                    *changed = true;
                }
            });
        });

        ui.add_space(12.0);
        field_label(ui, t, "Modo de cor");
        if segmented_control(
            ui,
            t,
            &mut profile.theme.mode,
            &[
                (ThemeMode::Dark, None, "Escuro"),
                (ThemeMode::Light, None, "Claro"),
                (ThemeMode::Custom, None, "Personalizado"),
            ],
        ) {
            *changed = true;
        }

        ui.add_space(14.0);
        field_label(ui, t, "Presets rápidos");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for preset in PRESETS {
                let active = profile.theme.mode == ThemeMode::Custom
                    && profile.theme.accent_rgb == preset.accent
                    && profile.theme.bg_rgb == preset.bg;
                if preset_chip(ui, t, preset.name, preset.accent, active) {
                    if preset.name == "Flame" {
                        profile.theme.mode = ThemeMode::Dark;
                        profile.theme.custom_icon_color = false;
                    } else {
                        profile.theme.mode = ThemeMode::Custom;
                        profile.theme.custom_base_dark = preset.base_dark;
                        profile.theme.accent_rgb = preset.accent;
                        profile.theme.bg_rgb = preset.bg;
                        profile.theme.surface_rgb = preset.surface;
                        profile.theme.icon_rgb = preset.accent;
                        profile.theme.custom_icon_color = true;
                    }
                    *changed = true;
                }
            }
        });

        if profile.theme.mode == ThemeMode::Custom {
            ui.add_space(14.0);
            if ui
                .checkbox(
                    &mut profile.theme.custom_base_dark,
                    RichText::new("Usar base escura (texto claro)")
                        .size(12.5)
                        .color(t.text_primary),
                )
                .changed()
            {
                *changed = true;
            }
            ui.add_space(8.0);

            if color_picker_row(
                ui,
                t,
                "Cor de acento",
                "Botões principais, foco e destaques",
                &mut profile.theme.accent_rgb,
            ) {
                *changed = true;
            }
            ui.add_space(6.0);
            if color_picker_row(
                ui,
                t,
                "Fundo principal",
                "Plano de fundo da janela",
                &mut profile.theme.bg_rgb,
            ) {
                *changed = true;
            }
            ui.add_space(6.0);
            if color_picker_row(
                ui,
                t,
                "Superfícies (cards)",
                "Painéis de membros, chat e documentos",
                &mut profile.theme.surface_rgb,
            ) {
                *changed = true;
            }
        }

        ui.add_space(16.0);
        ui.separator();
        ui.add_space(12.0);

        field_label(ui, t, "Ícone do Flame Connect");
        Frame::new()
            .fill(t.bg_input)
            .stroke(Stroke::new(1.0, t.border_subtle))
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    Frame::new()
                        .fill(t.bg_surface)
                        .stroke(Stroke::new(1.0, t.border_subtle))
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            if let Some(tex) = logo_tex {
                                ui.add(
                                    egui::Image::new(tex).fit_to_exact_size(Vec2::splat(36.0)),
                                );
                            } else {
                                ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                            }
                        });

                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let force_custom = profile.theme.mode == ThemeMode::Custom;
                        if !force_custom
                            && ui
                                .checkbox(
                                    &mut profile.theme.custom_icon_color,
                                    RichText::new("Cor personalizada no ícone")
                                        .size(12.5)
                                        .color(t.text_primary),
                                )
                                .changed()
                        {
                            *changed = true;
                        } else if force_custom {
                            ui.label(
                                RichText::new("Ícone monocromático colorido")
                                    .size(12.5)
                                    .strong()
                                    .color(t.text_primary),
                            );
                        }

                        if profile.theme.custom_icon_color || force_custom {
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .color_edit_button_srgb(&mut profile.theme.icon_rgb)
                                    .changed()
                                {
                                    *changed = true;
                                }
                                let [r, g, b] = profile.theme.icon_rgb;
                                ui.label(
                                    RichText::new(format!("#{r:02X}{g:02X}{b:02X}"))
                                        .monospace()
                                        .size(11.5)
                                        .color(t.text_secondary),
                                );
                                if pill_button(
                                    ui,
                                    t,
                                    None,
                                    "Usar acento",
                                    PillVariant::Secondary,
                                    None,
                                    22.0,
                                )
                                .clicked()
                                {
                                    profile.theme.icon_rgb = profile.theme.accent_rgb;
                                    *changed = true;
                                }
                            });
                        } else {
                            ui.label(
                                RichText::new("Gradiente original do Flame Connect")
                                    .size(11.0)
                                    .color(t.text_muted),
                            );
                        }
                    });
                });
            });

        ui.add_space(14.0);
        if ui
            .checkbox(
                &mut profile.theme.sidebar_always_expanded,
                RichText::new("Manter barra lateral sempre expandida")
                    .size(12.5)
                    .color(t.text_primary),
            )
            .changed()
        {
            *changed = true;
        }
    });
}

fn render_network_and_docs_cards(
    ui: &mut Ui,
    t: &ResolvedTheme,
    profile: &mut UserProfile,
    changed: &mut bool,
    action: &mut Option<SettingsAction>,
) {
    surface_panel(ui, t, |ui| {
        section_header(ui, t, Icon::Sliders, "Rede & Performance (Jogos)", None);
        ui.add_space(12.0);

        field_label(ui, t, "Limite de banda para arquivos");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for &(mbps, label) in &[
                (0u32, "Ilimitado"),
                (5, "5 MB/s"),
                (10, "10 MB/s"),
                (25, "25 MB/s"),
                (50, "50 MB/s"),
            ] {
                let active = profile.network.file_bandwidth_limit_mbps == mbps;
                if option_chip(ui, t, label, active) {
                    profile.network.file_bandwidth_limit_mbps = mbps;
                    *changed = true;
                }
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("Limita a velocidade dos arquivos para manter o ping do jogo estável.")
                .size(11.0)
                .color(t.text_muted),
        );

        ui.add_space(14.0);
        field_label(ui, t, "MTU da rede virtual");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for &(mtu, label) in &[(1140u16, "1140 (Padrão)"), (1280, "1280"), (1400, "1400")] {
                let active = profile.network.mtu == mtu;
                if option_chip(ui, t, label, active) {
                    profile.network.mtu = mtu;
                    *changed = true;
                }
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("Aplicado ao iniciar ou entrar na próxima sala.")
                .size(11.0)
                .color(t.text_muted),
        );

        ui.add_space(14.0);
        if ui
            .checkbox(
                &mut profile.network.enable_mc_lan_bridge,
                RichText::new("Ponte LAN automática do Minecraft (UDP 4445)")
                    .size(12.5)
                    .color(t.text_primary),
            )
            .changed()
        {
            *changed = true;
        }

        ui.add_space(14.0);
        field_label(ui, t, "Servidor relay próprio padrão (opcional)");
        let fw = ui.available_width();
        if styled_text_input(
            ui,
            t,
            &mut profile.last_custom_relay,
            "Deixe vazio para usar os relays do Iroh",
            false,
            true,
            fw,
        )
        .changed()
        {
            *changed = true;
        }
    });

    ui.add_space(14.0);

    surface_panel(ui, t, |ui| {
        section_header(ui, t, Icon::File, "Documentos", None);
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Tamanho máximo por arquivo")
                    .size(12.0)
                    .strong()
                    .color(t.text_secondary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                badge_pill(
                    ui,
                    &format!("{} MiB", profile.network.max_file_size_mib),
                    t.accent_hover,
                    t.accent_subtle,
                );
            });
        });
        ui.add_space(4.0);
        if ui
            .add(
                egui::Slider::new(&mut profile.network.max_file_size_mib, 10..=500)
                    .step_by(5.0)
                    .show_value(false),
            )
            .changed()
        {
            *changed = true;
        }

        ui.add_space(14.0);
        field_label(ui, t, "Pasta de downloads");
        let resolved_dir = profile.network.resolved_download_dir();
        Frame::new()
            .fill(t.bg_input)
            .stroke(Stroke::new(1.0, t.border_subtle))
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(
                        RichText::new(resolved_dir.display().to_string())
                            .monospace()
                            .size(11.0)
                            .color(t.text_secondary),
                    )
                    .truncate(),
                );
            });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if pill_button(
                ui,
                t,
                Some(Icon::Folder),
                "Escolher pasta",
                PillVariant::Secondary,
                None,
                28.0,
            )
            .clicked()
            {
                *action = Some(SettingsAction::PickDownloadDir);
            }
            if pill_button(
                ui,
                t,
                None,
                "Abrir pasta",
                PillVariant::Secondary,
                None,
                28.0,
            )
            .clicked()
            {
                *action = Some(SettingsAction::OpenDownloadDir(resolved_dir));
            }
            if profile.network.custom_download_dir.is_some()
                && pill_button(
                    ui,
                    t,
                    Some(Icon::RotateCcw),
                    "Padrão",
                    PillVariant::Secondary,
                    None,
                    28.0,
                )
                .clicked()
            {
                profile.network.custom_download_dir = None;
                *changed = true;
            }
        });
    });
}

fn color_picker_row(
    ui: &mut Ui,
    t: &ResolvedTheme,
    label: &str,
    hint: &str,
    rgb: &mut [u8; 3],
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(RichText::new(label).size(12.5).color(t.text_primary));
            ui.label(RichText::new(hint).size(10.5).color(t.text_muted));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.color_edit_button_srgb(rgb).changed() {
                changed = true;
            }
            ui.label(
                RichText::new(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]))
                    .monospace()
                    .size(11.0)
                    .color(t.text_secondary),
            );
        });
    });
    changed
}

fn preset_chip(ui: &mut Ui, t: &ResolvedTheme, name: &str, rgb: [u8; 3], active: bool) -> bool {
    let font = egui::FontId::proportional(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap(name.to_string(), font, Color32::WHITE);
    let w = galley.size().x + 30.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let (bg, border, fg) = if active {
        (t.accent_subtle, t.accent_border, t.text_primary)
    } else if resp.hovered() {
        (t.bg_hover, t.border_highlight, t.text_primary)
    } else {
        (t.bg_elevated, t.border_subtle, t.text_secondary)
    };

    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_PILL), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_PILL),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let dot = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    ui.painter()
        .circle_filled(Pos2::new(rect.left() + 12.0, rect.center().y), 4.5, dot);
    ui.painter().galley(
        Pos2::new(rect.left() + 21.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );

    resp.clicked()
}

fn option_chip(ui: &mut Ui, t: &ResolvedTheme, label: &str, active: bool) -> bool {
    let font = egui::FontId::proportional(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let w = galley.size().x + 20.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let (bg, border, fg) = if active {
        (t.accent_subtle, t.accent_border, t.accent_hover)
    } else if resp.hovered() {
        (t.bg_hover, t.border_highlight, t.text_primary)
    } else {
        (t.bg_elevated, t.border_subtle, t.text_secondary)
    };

    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_SM),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    ui.painter().galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );

    resp.clicked()
}
