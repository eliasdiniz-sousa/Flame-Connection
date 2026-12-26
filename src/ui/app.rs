use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};
use tokio::runtime::Handle;

use crate::core::clipboard::copy_to_clipboard;
use crate::core::files::{open_folder, pick_file_to_share, pick_folder};
use crate::core::protocol::{DEFAULT_PREFIX_LEN, DEFAULT_SUBNET_BASE};
use crate::core::security::sanitize_nickname;
use crate::core::state::{
    format_bytes, ConnectionPath, EngineCommand, FileTransferStatus, Role, RoomSnapshot,
    RoomStatus,
};
use crate::core::storage::{HostPeerRecord, HostRegistry, ThemeSettings, UserProfile};
use crate::core::{FlameEngine, GuestConfig, HostConfig};
use crate::ui::chat_panel::{render_chat_panel, ChatAction, ChatUiState};
use crate::ui::files_panel::{render_files_panel, FilesAction};
use crate::ui::icons::{paint_icon, Icon};
use crate::ui::layout::LayoutMode;
use crate::ui::logo::load_logo_image_tinted;
use crate::ui::settings_panel::{render_settings_panel, SettingsAction};
use crate::ui::theme::{self, apply_flame_theme, ResolvedTheme};
use crate::ui::widgets::{
    avatar_circle, badge_pill, bottom_nav_item, drop_overlay, field_label, guide_step,
    icon_button, nav_icon_only, nav_item, paint_flame_accent_strip, paint_top_highlight,
    pill_button, section_header, segmented_control, signal_bars, styled_text_input, surface_panel,
    surface_panel_sized, PillVariant,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectView {
    Host,
    Join,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomLeftTab {
    Lan,
    Logs,
    Registry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MobileRoomTab {
    Members,
    Chat,
    Docs,
    More,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SquareRoomTab {
    Network,
    Chat,
    DocsHost,
}

pub struct FlameApp {
    rt: Handle,
    engine: Option<FlameEngine>,
    logo_tex: Option<egui::TextureHandle>,
    cached_logo_tint: Option<Option<[u8; 3]>>,

    profile: UserProfile,
    resolved_theme: ResolvedTheme,
    applied_theme_settings: ThemeSettings,

    saved_friends: Vec<HostPeerRecord>,
    editing_name: bool,
    name_draft: String,
    sidebar_expanded: bool,
    show_settings: bool,

    connect_view: ConnectView,
    bottom_left_tab: BottomLeftTab,
    mobile_tab: MobileRoomTab,
    square_tab: SquareRoomTab,

    room_name: String,
    host_password: String,
    show_host_pass: bool,
    custom_relay: String,
    show_advanced: bool,

    invite_input: String,
    join_password: String,
    show_join_pass: bool,
    form_error: Option<String>,

    chat_state: ChatUiState,
    pending_file_pick: Option<Receiver<Option<PathBuf>>>,
    pending_folder_pick: Option<Receiver<Option<PathBuf>>>,

    toast: Option<(String, Instant)>,
    copied_key: Option<(String, Instant)>,
}

impl FlameApp {
    pub fn new(rt: Handle, profile: UserProfile) -> Self {
        let saved_friends = HostRegistry::load().list_records();
        let name_draft = profile.display_name.clone();
        let room_name = profile.last_room_name.clone();
        let custom_relay = profile.last_custom_relay.clone();
        let resolved_theme = ResolvedTheme::from_settings(&profile.theme);
        let applied_theme_settings = profile.theme.clone();
        Self {
            rt,
            engine: None,
            logo_tex: None,
            cached_logo_tint: None,
            profile,
            resolved_theme,
            applied_theme_settings,
            saved_friends,
            editing_name: false,
            name_draft,
            sidebar_expanded: false,
            show_settings: false,
            connect_view: ConnectView::Host,
            bottom_left_tab: BottomLeftTab::Lan,
            mobile_tab: MobileRoomTab::Members,
            square_tab: SquareRoomTab::Network,
            room_name,
            host_password: String::new(),
            show_host_pass: false,
            custom_relay,
            show_advanced: false,
            invite_input: String::new(),
            join_password: String::new(),
            show_join_pass: false,
            form_error: None,
            chat_state: ChatUiState::default(),
            pending_file_pick: None,
            pending_folder_pick: None,
            toast: None,
            copied_key: None,
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn copy_text(&mut self, ctx: &egui::Context, key: &str, text: &str, label: impl Into<String>) {
        ctx.copy_text(text.to_string());
        let _ = copy_to_clipboard(text);
        self.copied_key = Some((key.to_string(), Instant::now()));
        self.show_toast(label);
    }

    fn is_copied(&self, key: &str) -> bool {
        self.copied_key
            .as_ref()
            .is_some_and(|(k, ts)| k == key && ts.elapsed() < Duration::from_secs(2))
    }

    fn save_name(&mut self) {
        let clean = sanitize_nickname(&self.name_draft);
        self.profile.display_name = clean.clone();
        self.name_draft = clean.clone();
        self.profile.save();
        self.editing_name = false;
        if let Some(eng) = &self.engine {
            eng.send_command(EngineCommand::RenameSelf(clean.clone()));
        }
        self.show_toast(format!("Nome alterado para {clean}"));
    }

    fn start_host(&mut self) {
        let room = if self.room_name.trim().is_empty() {
            "Sala Flame".to_string()
        } else {
            self.room_name.trim().to_string()
        };
        let relay = (!self.custom_relay.trim().is_empty())
            .then(|| self.custom_relay.trim().to_string());
        let password = (!self.host_password.is_empty()).then(|| self.host_password.clone());

        self.profile.last_room_name = room.clone();
        self.profile.last_custom_relay = self.custom_relay.trim().to_string();
        self.profile.save();

        self.form_error = None;
        self.show_settings = false;
        self.bottom_left_tab = BottomLeftTab::Lan;
        self.mobile_tab = MobileRoomTab::Members;
        self.square_tab = SquareRoomTab::Network;
        let cfg = HostConfig {
            peer_name: self.profile.display_name.clone(),
            room_name: room,
            password,
            custom_relay: relay,
            mtu: self.profile.network.clamped_mtu(),
            subnet_base: DEFAULT_SUBNET_BASE,
            prefix_len: DEFAULT_PREFIX_LEN,
            enable_mc_lan_bridge: self.profile.network.enable_mc_lan_bridge,
            file_bandwidth_limit_mbps: self.profile.network.file_bandwidth_limit_mbps,
            max_file_size_mib: self.profile.network.clamped_max_file_size_mib(),
            custom_download_dir: self.profile.network.custom_download_path(),
        };
        self.engine = Some(FlameEngine::start_host(&self.rt, cfg));
    }

    fn start_join(&mut self) {
        let code = self.invite_input.trim();
        if !code.starts_with("flame://") {
            self.form_error =
                Some("Cole um código de convite válido (começa com flame://)".to_string());
            return;
        }
        self.form_error = None;
        self.show_settings = false;
        self.bottom_left_tab = BottomLeftTab::Lan;
        self.mobile_tab = MobileRoomTab::Members;
        self.square_tab = SquareRoomTab::Network;
        let password = (!self.join_password.is_empty()).then(|| self.join_password.clone());
        let cfg = GuestConfig {
            peer_name: self.profile.display_name.clone(),
            invite_code: code.to_string(),
            password,
            mtu_override: Some(self.profile.network.clamped_mtu()),
            enable_mc_lan_bridge: self.profile.network.enable_mc_lan_bridge,
            file_bandwidth_limit_mbps: self.profile.network.file_bandwidth_limit_mbps,
            max_file_size_mib: self.profile.network.clamped_max_file_size_mib(),
            custom_download_dir: self.profile.network.custom_download_path(),
        };
        self.engine = Some(FlameEngine::start_guest(&self.rt, cfg));
    }

    fn disconnect(&mut self) {
        if let Some(eng) = self.engine.take() {
            eng.stop();
        }
        self.chat_state = ChatUiState::default();
        self.saved_friends = HostRegistry::load().list_records();
        self.show_toast("Desconectado da rede");
    }

    fn trigger_file_picker(&mut self) {
        if self.pending_file_pick.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending_file_pick = Some(rx);
        std::thread::spawn(move || {
            let picked = pick_file_to_share();
            let _ = tx.send(picked);
        });
    }

    fn trigger_folder_picker(&mut self) {
        if self.pending_folder_pick.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending_folder_pick = Some(rx);
        std::thread::spawn(move || {
            let picked = pick_folder();
            let _ = tx.send(picked);
        });
    }

    fn share_file_path(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("documento")
            .to_string();
        if let Some(eng) = &self.engine {
            eng.send_command(EngineCommand::ShareFile(path));
            self.show_toast(format!("Compartilhando {name}..."));
        }
    }

    fn handle_files_action(&mut self, action: FilesAction) {
        match action {
            FilesAction::PickAndShare => self.trigger_file_picker(),
            FilesAction::Download(file_id) => {
                if let Some(eng) = &self.engine {
                    eng.send_command(EngineCommand::DownloadFile { file_id });
                    self.show_toast("Download iniciado...");
                }
            }
            FilesAction::OpenFolder(path) => {
                if !open_folder(&path) {
                    self.show_toast("Não foi possível abrir a pasta");
                }
            }
        }
    }

    fn dispatch_chat_actions(&mut self, actions: Vec<ChatAction>) {
        for act in actions {
            match act {
                ChatAction::Send { text, reply_to } => {
                    if let Some(eng) = &self.engine {
                        eng.send_command(EngineCommand::SendChat { text, reply_to });
                    }
                }
                ChatAction::React { msg_id, reaction } => {
                    if let Some(eng) = &self.engine {
                        eng.send_command(EngineCommand::ReactChat { msg_id, reaction });
                    }
                }
                ChatAction::SetTyping(is_typing) => {
                    if let Some(eng) = &self.engine {
                        eng.send_command(EngineCommand::SetTyping(is_typing));
                    }
                }
                ChatAction::AttachFile => self.trigger_file_picker(),
                ChatAction::DownloadFile(id) => {
                    self.handle_files_action(FilesAction::Download(id));
                }
                ChatAction::OpenFolder(p) => {
                    self.handle_files_action(FilesAction::OpenFolder(p));
                }
            }
        }
    }

    fn sync_theme_and_logo(&mut self, ctx: &egui::Context) {
        if self.profile.theme != self.applied_theme_settings {
            self.resolved_theme = ResolvedTheme::from_settings(&self.profile.theme);
            apply_flame_theme(ctx, &self.resolved_theme);
            self.applied_theme_settings = self.profile.theme.clone();
        }

        let desired_tint = ResolvedTheme::effective_logo_tint(&self.profile.theme);
        if self.cached_logo_tint != Some(desired_tint) {
            self.cached_logo_tint = Some(desired_tint);
            if let Some(img) = load_logo_image_tinted(desired_tint) {
                self.logo_tex =
                    Some(ctx.load_texture("flame-logo", img, egui::TextureOptions::LINEAR));
            }
        }
    }

    fn status_dot_color(t: &ResolvedTheme, snap_opt: Option<&RoomSnapshot>) -> Color32 {
        match snap_opt {
            Some(snap) => match snap.status {
                RoomStatus::Online => t.success,
                RoomStatus::Starting | RoomStatus::Connecting => t.warning,
                RoomStatus::Error(_) => t.danger,
                _ => t.text_muted,
            },
            None => t.text_muted,
        }
    }
}

impl eframe::App for FlameApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sync_theme_and_logo(&ctx);

        // Poll async OS file picker result
        if let Some(rx) = &self.pending_file_pick {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.pending_file_pick = None;
                    self.share_file_path(path);
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending_file_pick = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
            }
        }

        // Poll async OS folder picker result
        if let Some(rx) = &self.pending_folder_pick {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.pending_folder_pick = None;
                    self.profile.network.custom_download_dir = Some(path.display().to_string());
                    self.profile.save();
                    self.show_toast("Pasta de downloads atualizada");
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending_folder_pick = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
            }
        }

        // Handle native drag-and-drop file sharing when connected
        if self.engine.is_some() {
            let dropped: Vec<PathBuf> = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect()
            });
            for path in dropped {
                self.share_file_path(path);
            }
        }

        if let Some((_, ts)) = &self.toast {
            if ts.elapsed() > Duration::from_secs(3) {
                self.toast = None;
            }
        }
        if let Some((_, ts)) = &self.copied_key {
            if ts.elapsed() > Duration::from_secs(2) {
                self.copied_key = None;
            }
        }

        let snap_opt = self.engine.as_ref().and_then(|e| e.snapshot());

        // Low-CPU repainting: 500ms when connected, 100ms during active download, event-driven when idle
        if let Some(snap) = &snap_opt {
            let downloading = snap
                .shared_files
                .iter()
                .any(|f| matches!(f.status, FileTransferStatus::Downloading { .. }));
            if downloading {
                ctx.request_repaint_after(Duration::from_millis(100));
            } else {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }

        let layout_mode = LayoutMode::from_size(ctx.content_rect().size());
        let t = self.resolved_theme.clone();

        match layout_mode {
            LayoutMode::Desktop => {
                // Hover-to-expand sidebar (or pinned expanded via Settings)
                let hover_pos = ctx.input(|i| i.pointer.hover_pos());
                let trigger_width = if self.sidebar_expanded {
                    theme::SIDEBAR_EXPANDED + 4.0
                } else {
                    theme::SIDEBAR_COLLAPSED + 4.0
                };
                let hovered = hover_pos.is_some_and(|p| p.x <= trigger_width);
                self.sidebar_expanded =
                    self.profile.theme.sidebar_always_expanded || hovered || self.editing_name;

                let target = if self.sidebar_expanded { 1.0 } else { 0.0 };
                let anim_t = ctx.animate_value_with_time(
                    egui::Id::unique("flame_sidebar_expand"),
                    target,
                    0.16,
                );
                let sidebar_width =
                    egui::lerp(theme::SIDEBAR_COLLAPSED..=theme::SIDEBAR_EXPANDED, anim_t);
                let expanded = anim_t > 0.52;
                let side_margin = if expanded {
                    Margin::symmetric(14, 16)
                } else {
                    Margin::symmetric(10, 16)
                };

                egui::Panel::left("flame_sidebar")
                    .exact_size(sidebar_width)
                    .resizable(false)
                    .frame(
                        Frame::new()
                            .fill(t.bg_sidebar)
                            .inner_margin(side_margin)
                            .stroke(Stroke::new(1.0, t.border_subtle)),
                    )
                    .show(ui, |ui| {
                        ui.set_clip_rect(ui.max_rect());
                        self.render_sidebar(ui, &ctx, &t, snap_opt.as_ref(), expanded);
                    });

                egui::CentralPanel::default()
                    .frame(
                        Frame::new()
                            .fill(t.bg_canvas)
                            .inner_margin(Margin::symmetric(24, 18)),
                    )
                    .show(ui, |ui| {
                        if self.show_settings {
                            self.render_settings_view(ui, &ctx, &t, layout_mode);
                        } else if let Some(snap) = &snap_opt {
                            self.render_room_dashboard(ui, &ctx, &t, snap);
                        } else {
                            self.render_connect_view(ui, &t);
                        }
                    });
            }

            LayoutMode::SquareCompact => {
                egui::Panel::top("flame_square_top")
                    .exact_size(52.0)
                    .resizable(false)
                    .frame(
                        Frame::new()
                            .fill(t.bg_sidebar)
                            .inner_margin(Margin::symmetric(14, 8))
                            .stroke(Stroke::new(1.0, t.border_subtle)),
                    )
                    .show(ui, |ui| {
                        self.render_square_top_bar(ui, &ctx, &t, snap_opt.as_ref());
                    });

                egui::Panel::bottom("flame_bottom_nav")
                    .exact_size(54.0)
                    .resizable(false)
                    .frame(
                        Frame::new()
                            .fill(t.bg_sidebar)
                            .inner_margin(Margin::symmetric(10, 5))
                            .stroke(Stroke::new(1.0, t.border_subtle)),
                    )
                    .show(ui, |ui| {
                        self.render_square_bottom_bar(ui, &t, snap_opt.as_ref());
                    });

                egui::CentralPanel::default()
                    .frame(
                        Frame::new()
                            .fill(t.bg_canvas)
                            .inner_margin(Margin::symmetric(14, 12)),
                    )
                    .show(ui, |ui| {
                        if self.show_settings {
                            self.render_settings_view(ui, &ctx, &t, layout_mode);
                        } else if let Some(snap) = &snap_opt {
                            self.render_square_room(ui, &ctx, &t, snap);
                        } else {
                            self.render_compact_connect(ui, &t, false);
                        }
                    });
            }

            LayoutMode::MobileNarrow => {
                egui::Panel::top("flame_mobile_top")
                    .exact_size(46.0)
                    .resizable(false)
                    .frame(
                        Frame::new()
                            .fill(t.bg_sidebar)
                            .inner_margin(Margin::symmetric(10, 6))
                            .stroke(Stroke::new(1.0, t.border_subtle)),
                    )
                    .show(ui, |ui| {
                        self.render_mobile_top_bar(ui, &ctx, &t, snap_opt.as_ref());
                    });

                egui::Panel::bottom("flame_bottom_nav")
                    .exact_size(54.0)
                    .resizable(false)
                    .frame(
                        Frame::new()
                            .fill(t.bg_sidebar)
                            .inner_margin(Margin::symmetric(6, 5))
                            .stroke(Stroke::new(1.0, t.border_subtle)),
                    )
                    .show(ui, |ui| {
                        self.render_mobile_bottom_bar(ui, &t, snap_opt.as_ref());
                    });

                egui::CentralPanel::default()
                    .frame(
                        Frame::new()
                            .fill(t.bg_canvas)
                            .inner_margin(Margin::symmetric(10, 10)),
                    )
                    .show(ui, |ui| {
                        if self.show_settings {
                            self.render_settings_view(ui, &ctx, &t, layout_mode);
                        } else if let Some(snap) = &snap_opt {
                            self.render_mobile_room(ui, &ctx, &t, snap);
                        } else {
                            self.render_compact_connect(ui, &t, true);
                        }
                    });
            }
        }

        // Drag-and-drop visual overlay when hovering files over window while connected
        if self.engine.is_some() {
            let hovered_files = ctx.input(|i| i.raw.hovered_files.len());
            if hovered_files > 0 {
                drop_overlay(&ctx, &t, hovered_files);
            }
        }

        // Floating toast (bottom-right; lifted above bottom nav bar in both SquareCompact & MobileNarrow)
        if let Some((msg, _)) = &self.toast {
            let y_offset = if layout_mode.is_compact() { -66.0 } else { -20.0 };
            egui::Area::new(egui::Id::unique("flame_toast"))
                .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-16.0, y_offset))
                .order(egui::Order::Foreground)
                .show(&ctx, |ui| {
                    let resp = Frame::new()
                        .fill(t.bg_elevated)
                        .stroke(Stroke::new(1.0, t.success_border))
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                                paint_icon(ui.painter(), rect, Icon::Check, t.success);
                                ui.label(RichText::new(msg).size(12.0).color(t.text_primary));
                            });
                        })
                        .response;
                    if t.is_dark {
                        paint_top_highlight(ui.painter(), resp.rect, theme::RADIUS_SM as f32, &t);
                    }
                });
        }
    }
}

impl FlameApp {
    fn render_settings_view(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        layout_mode: LayoutMode,
    ) {
        let in_room = self.engine.is_some();
        let out = render_settings_panel(
            ui,
            t,
            &mut self.profile,
            self.logo_tex.as_ref(),
            in_room,
            layout_mode,
        );
        if out.changed {
            self.custom_relay = self.profile.last_custom_relay.clone();
            self.profile.network.sanitize();
            self.profile.save();
            self.sync_theme_and_logo(ctx);
        }
        if let Some(act) = out.action {
            match act {
                SettingsAction::Close => self.show_settings = false,
                SettingsAction::PickDownloadDir => self.trigger_folder_picker(),
                SettingsAction::OpenDownloadDir(dir) => {
                    if !open_folder(&dir) {
                        self.show_toast("Não foi possível abrir a pasta");
                    }
                }
            }
        }
    }

    // =========================================================================
    // MOBILE NARROW (< 460px) CHROME & VIEWS
    // =========================================================================

    fn render_mobile_top_bar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        snap_opt: Option<&RoomSnapshot>,
    ) {
        let dot_col = Self::status_dot_color(t, snap_opt);
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            if let Some(tex) = &self.logo_tex {
                ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(24.0)));
            }
            let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
            ui.painter().circle_filled(dr.center(), 3.8, dot_col);

            let title = snap_opt
                .map(|s| s.room_name.as_str())
                .unwrap_or("Flame Connect");
            let max_title_w = (ui.available_width() - 72.0).max(80.0);
            ui.add_sized(
                [max_title_w, 24.0],
                egui::Label::new(
                    RichText::new(title)
                        .size(14.0)
                        .strong()
                        .color(t.text_primary),
                )
                .truncate(),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let cfg_col = if self.show_settings {
                    t.accent_hover
                } else {
                    t.text_secondary
                };
                if icon_button(ui, t, Icon::Settings, cfg_col, "Configurações").clicked() {
                    self.show_settings = !self.show_settings;
                }
                if let Some(snap) = snap_opt {
                    if !snap.invite_code.is_empty() {
                        let copied = self.is_copied("invite");
                        let (ic, col, tip) = if copied {
                            (Icon::Check, t.success, "Convite copiado")
                        } else {
                            (Icon::Copy, t.accent_hover, "Copiar convite")
                        };
                        if icon_button(ui, t, ic, col, tip).clicked() {
                            self.copy_text(
                                ctx,
                                "invite",
                                &snap.invite_code,
                                "Código de convite copiado",
                            );
                        }
                    }
                }
            });
        });
    }

    fn render_mobile_bottom_bar(
        &mut self,
        ui: &mut egui::Ui,
        t: &ResolvedTheme,
        snap_opt: Option<&RoomSnapshot>,
    ) {
        let avail_w = ui.available_width();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if let Some(snap) = snap_opt {
                let item_w = (avail_w / 5.0).floor();
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Users,
                    "Membros",
                    !self.show_settings && self.mobile_tab == MobileRoomTab::Members,
                    Some(snap.peers.len()),
                    item_w,
                ) {
                    self.show_settings = false;
                    self.mobile_tab = MobileRoomTab::Members;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Chat,
                    "Chat",
                    !self.show_settings && self.mobile_tab == MobileRoomTab::Chat,
                    None,
                    item_w,
                ) {
                    self.show_settings = false;
                    self.mobile_tab = MobileRoomTab::Chat;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::File,
                    "Docs",
                    !self.show_settings && self.mobile_tab == MobileRoomTab::Docs,
                    (!snap.shared_files.is_empty()).then_some(snap.shared_files.len()),
                    item_w,
                ) {
                    self.show_settings = false;
                    self.mobile_tab = MobileRoomTab::Docs;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Shield,
                    "Mais",
                    !self.show_settings && self.mobile_tab == MobileRoomTab::More,
                    None,
                    item_w,
                ) {
                    self.show_settings = false;
                    self.mobile_tab = MobileRoomTab::More;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Settings,
                    "Config",
                    self.show_settings,
                    None,
                    item_w,
                ) {
                    self.show_settings = !self.show_settings;
                }
            } else {
                let item_w = (avail_w / 3.0).floor();
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Plus,
                    "Criar",
                    !self.show_settings && self.connect_view == ConnectView::Host,
                    None,
                    item_w,
                ) {
                    self.show_settings = false;
                    self.connect_view = ConnectView::Host;
                    self.form_error = None;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Link,
                    "Entrar",
                    !self.show_settings && self.connect_view == ConnectView::Join,
                    None,
                    item_w,
                ) {
                    self.show_settings = false;
                    self.connect_view = ConnectView::Join;
                    self.form_error = None;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Settings,
                    "Config",
                    self.show_settings,
                    None,
                    item_w,
                ) {
                    self.show_settings = true;
                }
            }
        });
    }

    fn render_mobile_room(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        snap: &RoomSnapshot,
    ) {
        self.render_banners(ui, ctx, t, snap);

        let avail = ui.available_size();
        match self.mobile_tab {
            MobileRoomTab::Members => {
                surface_panel_sized(ui, t, avail, |ui| {
                    section_header(ui, t, Icon::Users, "Membros", Some(snap.peers.len()));
                    ui.add_space(6.0);
                    self.render_members_panel(ui, ctx, t, snap, true);
                });
            }
            MobileRoomTab::Chat => {
                let mut actions = Vec::new();
                surface_panel_sized(ui, t, avail, |ui| {
                    actions = render_chat_panel(ui, t, &mut self.chat_state, snap);
                });
                self.dispatch_chat_actions(actions);
            }
            MobileRoomTab::Docs => {
                let mut file_action = None;
                let max_mib = self.profile.network.clamped_max_file_size_mib();
                surface_panel_sized(ui, t, avail, |ui| {
                    file_action = render_files_panel(ui, t, snap, max_mib);
                });
                if let Some(fa) = file_action {
                    self.handle_files_action(fa);
                }
            }
            MobileRoomTab::More => {
                egui::ScrollArea::vertical()
                    .id_salt("mobile_more_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        surface_panel(ui, t, |ui| {
                            section_header(
                                ui,
                                t,
                                Icon::Gamepad,
                                "Jogos LAN",
                                (!snap.lan_worlds.is_empty()).then_some(snap.lan_worlds.len()),
                            );
                            ui.add_space(8.0);
                            self.render_lan_panel(ui, ctx, t, snap);
                        });

                        ui.add_space(10.0);

                        surface_panel(ui, t, |ui| {
                            self.render_bottom_left_panel(ui, ctx, t, snap, false);
                        });

                        ui.add_space(12.0);
                        let fw = ui.available_width();
                        if pill_button(
                            ui,
                            t,
                            Some(Icon::Power),
                            "Desconectar da sala",
                            PillVariant::Danger,
                            Some(fw),
                            36.0,
                        )
                        .clicked()
                        {
                            self.disconnect();
                        }
                    });
            }
        }
    }

    // =========================================================================
    // SQUARE COMPACT (460..780px wide or < 520px tall) CHROME & VIEWS
    // =========================================================================

    fn render_square_top_bar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        snap_opt: Option<&RoomSnapshot>,
    ) {
        let dot_col = Self::status_dot_color(t, snap_opt);
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if let Some(tex) = &self.logo_tex {
                ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(26.0)));
            }
            let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
            ui.painter().circle_filled(dr.center(), 4.0, dot_col);

            let title = snap_opt
                .map(|s| s.room_name.as_str())
                .unwrap_or("Flame Connect");
            ui.add(
                egui::Label::new(
                    RichText::new(title)
                        .size(15.0)
                        .strong()
                        .color(t.text_primary),
                )
                .truncate(),
            );

            if let Some(snap) = snap_opt {
                if let Some(ip) = snap.virtual_ip {
                    let ip_str = ip.to_string();
                    let resp = ui
                        .add(
                            egui::Label::new(
                                RichText::new(&ip_str)
                                    .monospace()
                                    .size(11.0)
                                    .color(t.accent_hover),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_text("Clique para copiar seu IP");
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        self.copy_text(ctx, "sq-ip", &ip_str, format!("IP {ip_str} copiado"));
                    }
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if self.engine.is_some()
                    && icon_button(ui, t, Icon::Power, t.danger, "Desconectar").clicked()
                {
                    self.disconnect();
                }

                let cfg_col = if self.show_settings {
                    t.accent_hover
                } else {
                    t.text_secondary
                };
                if icon_button(ui, t, Icon::Settings, cfg_col, "Configurações").clicked() {
                    self.show_settings = !self.show_settings;
                }

                if let Some(snap) = snap_opt {
                    if !snap.invite_code.is_empty() {
                        let copied = self.is_copied("invite");
                        let (ic, lbl, var) = if copied {
                            (Icon::Check, "Copiado", PillVariant::Success)
                        } else {
                            (Icon::Copy, "Convite", PillVariant::Primary)
                        };
                        if pill_button(ui, t, Some(ic), lbl, var, None, 28.0).clicked() {
                            self.copy_text(
                                ctx,
                                "invite",
                                &snap.invite_code,
                                "Código de convite copiado",
                            );
                        }
                    }
                }
            });
        });
    }

    fn render_square_bottom_bar(
        &mut self,
        ui: &mut egui::Ui,
        t: &ResolvedTheme,
        snap_opt: Option<&RoomSnapshot>,
    ) {
        let avail_w = ui.available_width();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if let Some(snap) = snap_opt {
                let item_w = (avail_w / 4.0).floor();
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Users,
                    "Rede",
                    !self.show_settings && self.square_tab == SquareRoomTab::Network,
                    Some(snap.peers.len()),
                    item_w,
                ) {
                    self.show_settings = false;
                    self.square_tab = SquareRoomTab::Network;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Chat,
                    "Chat",
                    !self.show_settings && self.square_tab == SquareRoomTab::Chat,
                    None,
                    item_w,
                ) {
                    self.show_settings = false;
                    self.square_tab = SquareRoomTab::Chat;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::File,
                    "Docs & Host",
                    !self.show_settings && self.square_tab == SquareRoomTab::DocsHost,
                    (!snap.shared_files.is_empty()).then_some(snap.shared_files.len()),
                    item_w,
                ) {
                    self.show_settings = false;
                    self.square_tab = SquareRoomTab::DocsHost;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Settings,
                    "Config",
                    self.show_settings,
                    None,
                    item_w,
                ) {
                    self.show_settings = !self.show_settings;
                }
            } else {
                let item_w = (avail_w / 3.0).floor();
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Plus,
                    "Criar Rede",
                    !self.show_settings && self.connect_view == ConnectView::Host,
                    None,
                    item_w,
                ) {
                    self.show_settings = false;
                    self.connect_view = ConnectView::Host;
                    self.form_error = None;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Link,
                    "Entrar",
                    !self.show_settings && self.connect_view == ConnectView::Join,
                    None,
                    item_w,
                ) {
                    self.show_settings = false;
                    self.connect_view = ConnectView::Join;
                    self.form_error = None;
                }
                if bottom_nav_item(
                    ui,
                    t,
                    Icon::Settings,
                    "Config",
                    self.show_settings,
                    None,
                    item_w,
                ) {
                    self.show_settings = !self.show_settings;
                }
            }
        });
    }

    fn render_square_room(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        snap: &RoomSnapshot,
    ) {
        self.render_banners(ui, ctx, t, snap);

        let avail = ui.available_size();
        let row_gap = 10.0;

        match self.square_tab {
            SquareRoomTab::Network => {
                let top_h = ((avail.y - row_gap) * 0.58).max(140.0);
                let bot_h = (avail.y - top_h - row_gap).max(110.0);

                surface_panel_sized(ui, t, Vec2::new(avail.x, top_h), |ui| {
                    section_header(ui, t, Icon::Users, "Membros da Rede", Some(snap.peers.len()));
                    ui.add_space(6.0);
                    self.render_members_panel(ui, ctx, t, snap, avail.x < 480.0);
                });

                ui.add_space(row_gap);

                surface_panel_sized(ui, t, Vec2::new(avail.x, bot_h), |ui| {
                    section_header(
                        ui,
                        t,
                        Icon::Gamepad,
                        "Jogos LAN",
                        (!snap.lan_worlds.is_empty()).then_some(snap.lan_worlds.len()),
                    );
                    ui.add_space(6.0);
                    self.render_lan_panel(ui, ctx, t, snap);
                });
            }
            SquareRoomTab::Chat => {
                let mut actions = Vec::new();
                surface_panel_sized(ui, t, avail, |ui| {
                    actions = render_chat_panel(ui, t, &mut self.chat_state, snap);
                });
                self.dispatch_chat_actions(actions);
            }
            SquareRoomTab::DocsHost => {
                let top_h = ((avail.y - row_gap) * 0.55).max(140.0);
                let bot_h = (avail.y - top_h - row_gap).max(110.0);

                let mut file_action = None;
                let max_mib = self.profile.network.clamped_max_file_size_mib();
                surface_panel_sized(ui, t, Vec2::new(avail.x, top_h), |ui| {
                    file_action = render_files_panel(ui, t, snap, max_mib);
                });
                if let Some(fa) = file_action {
                    self.handle_files_action(fa);
                }

                ui.add_space(row_gap);

                surface_panel_sized(ui, t, Vec2::new(avail.x, bot_h), |ui| {
                    self.render_bottom_left_panel(ui, ctx, t, snap, false);
                });
            }
        }
    }

    /// Compact single-column Connect view shared by `SquareCompact` and `MobileNarrow`.
    fn render_compact_connect(&mut self, ui: &mut egui::Ui, t: &ResolvedTheme, mobile: bool) {
        egui::ScrollArea::vertical()
            .id_salt("compact_connect_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                let card_w = if mobile {
                    avail_w
                } else {
                    avail_w.min(480.0)
                };
                let pad_left = ((avail_w - card_w) * 0.5).max(0.0);

                ui.horizontal(|ui| {
                    if pad_left > 0.0 {
                        ui.add_space(pad_left);
                    }
                    ui.allocate_ui_with_layout(
                        Vec2::new(card_w, ui.available_height()),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            let title = match self.connect_view {
                                ConnectView::Host => "Criar rede virtual",
                                ConnectView::Join => "Entrar em uma rede",
                            };
                            ui.label(
                                RichText::new(title)
                                    .size(if mobile { 18.0 } else { 20.0 })
                                    .strong()
                                    .color(t.text_primary),
                            );
                            ui.add_space(10.0);

                            self.render_connect_form_card(ui, t);

                            ui.add_space(12.0);
                            Frame::new()
                                .fill(t.bg_surface)
                                .stroke(Stroke::new(1.0, t.border_subtle))
                                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                .inner_margin(Margin::symmetric(12, 9))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(
                                            "Como jogar: crie ou entre na sala e abra o Minecraft para LAN (10.77.0.1).",
                                        )
                                        .size(11.5)
                                        .color(t.text_secondary),
                                    );
                                });
                        },
                    );
                });
            });
    }

    // =========================================================================
    // DESKTOP (>= 780x520) SIDEBAR, CONNECT & UNIFIED DASHBOARD
    // =========================================================================

    fn render_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        snap_opt: Option<&RoomSnapshot>,
        expanded: bool,
    ) {
        let (dot_col, status_bg, title_txt, sub_txt) = match snap_opt {
            Some(snap) => {
                let (c, bg) = match snap.status {
                    RoomStatus::Online => (t.success, t.success_bg),
                    RoomStatus::Starting | RoomStatus::Connecting => (t.warning, t.warning_bg),
                    RoomStatus::Error(_) => (t.danger, t.danger_bg),
                    _ => (t.text_muted, t.bg_surface),
                };
                let sub = snap
                    .virtual_ip
                    .map(|ip| ip.to_string())
                    .unwrap_or_else(|| "Aguardando IP...".to_string());
                (c, bg, snap.status.label().to_string(), sub)
            }
            None => (
                t.text_muted,
                t.bg_surface,
                "Desconectado".to_string(),
                "Pronto para jogar".to_string(),
            ),
        };

        if !expanded {
            ui.vertical_centered(|ui| {
                if let Some(tex) = &self.logo_tex {
                    ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(30.0)));
                }
                ui.add_space(16.0);

                let (pill_rect, pill_resp) =
                    ui.allocate_exact_size(Vec2::new(38.0, 32.0), Sense::hover());
                ui.painter()
                    .rect_filled(pill_rect, CornerRadius::same(theme::RADIUS_SM), status_bg);
                ui.painter().rect_stroke(
                    pill_rect,
                    CornerRadius::same(theme::RADIUS_SM),
                    Stroke::new(1.0, t.border_subtle),
                    StrokeKind::Inside,
                );
                ui.painter()
                    .circle_filled(pill_rect.center(), 4.5, dot_col);
                pill_resp.on_hover_text(format!("{title_txt} • {sub_txt}"));

                ui.add_space(14.0);

                if snap_opt.is_some() {
                    if nav_icon_only(ui, t, Icon::Users, "Sala ativa", !self.show_settings) {
                        self.show_settings = false;
                    }
                } else {
                    if nav_icon_only(
                        ui,
                        t,
                        Icon::Plus,
                        "Criar Rede",
                        !self.show_settings && self.connect_view == ConnectView::Host,
                    ) {
                        self.show_settings = false;
                        self.connect_view = ConnectView::Host;
                        self.form_error = None;
                    }
                    ui.add_space(4.0);
                    if nav_icon_only(
                        ui,
                        t,
                        Icon::Link,
                        "Entrar em Rede",
                        !self.show_settings && self.connect_view == ConnectView::Join,
                    ) {
                        self.show_settings = false;
                        self.connect_view = ConnectView::Join;
                        self.form_error = None;
                    }
                }
            });

            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                if self.engine.is_some() {
                    if icon_button(ui, t, Icon::Power, t.danger, "Desconectar").clicked() {
                        self.disconnect();
                    }
                    ui.add_space(6.0);
                }
                if nav_icon_only(ui, t, Icon::Settings, "Configurações", self.show_settings) {
                    self.show_settings = !self.show_settings;
                }
                ui.add_space(8.0);
                avatar_circle(ui, t, &self.profile.display_name, 30.0, Some(dot_col))
                    .on_hover_text(&self.profile.display_name);
            });
            return;
        }

        // Expanded Sidebar (232px)
        ui.horizontal(|ui| {
            if let Some(tex) = &self.logo_tex {
                ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(30.0)));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(
                    RichText::new("Flame Connect")
                        .size(15.5)
                        .strong()
                        .color(t.text_primary),
                );
                ui.label(
                    RichText::new("Rede Virtual P2P")
                        .size(10.5)
                        .color(t.text_muted),
                );
            });
        });

        ui.add_space(14.0);

        let status_resp = Frame::new()
            .fill(status_bg)
            .stroke(Stroke::new(1.0, t.border_subtle))
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::symmetric(11, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, dot_col);
                    ui.label(RichText::new(&title_txt).size(12.5).color(dot_col).strong());
                });
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&sub_txt)
                            .monospace()
                            .size(11.5)
                            .color(t.text_secondary),
                    );
                    if let Some(snap) = snap_opt {
                        if let Some(ip) = snap.virtual_ip {
                            let ip_str = ip.to_string();
                            let copied = self.is_copied("sidebar-ip");
                            let icon = if copied { Icon::Check } else { Icon::Copy };
                            let col = if copied { t.success } else { t.text_muted };
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, t, icon, col, "Copiar seu IP").clicked() {
                                    self.copy_text(
                                        ctx,
                                        "sidebar-ip",
                                        &ip_str,
                                        format!("IP {ip_str} copiado"),
                                    );
                                }
                            });
                        }
                    }
                });
            })
            .response;
        if t.is_dark {
            paint_top_highlight(ui.painter(), status_resp.rect, theme::RADIUS_MD as f32, t);
        }

        ui.add_space(16.0);
        ui.label(RichText::new("NAVEGAÇÃO").size(10.0).color(t.text_muted));
        ui.add_space(4.0);

        if let Some(snap) = snap_opt {
            if nav_item(
                ui,
                t,
                Icon::Users,
                "Sala ativa",
                !self.show_settings,
                Some(snap.peers.len()),
            ) {
                self.show_settings = false;
            }
        } else {
            if nav_item(
                ui,
                t,
                Icon::Plus,
                "Criar Rede",
                !self.show_settings && self.connect_view == ConnectView::Host,
                None,
            ) {
                self.show_settings = false;
                self.connect_view = ConnectView::Host;
                self.form_error = None;
            }
            ui.add_space(2.0);
            if nav_item(
                ui,
                t,
                Icon::Link,
                "Entrar em Rede",
                !self.show_settings && self.connect_view == ConnectView::Join,
                None,
            ) {
                self.show_settings = false;
                self.connect_view = ConnectView::Join;
                self.form_error = None;
            }
        }

        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            ui.label(
                RichText::new("Criptografia E2E • Iroh QUIC")
                    .size(10.0)
                    .color(t.text_muted),
            );
            ui.add_space(6.0);

            if self.engine.is_some() {
                if pill_button(
                    ui,
                    t,
                    Some(Icon::Power),
                    "Desconectar",
                    PillVariant::Danger,
                    Some(ui.available_width()),
                    34.0,
                )
                .clicked()
                {
                    self.disconnect();
                }
                ui.add_space(6.0);
            }

            if nav_item(
                ui,
                t,
                Icon::Settings,
                "Configurações",
                self.show_settings,
                None,
            ) {
                self.show_settings = !self.show_settings;
            }
            ui.add_space(8.0);

            Frame::new()
                .fill(t.bg_surface)
                .stroke(Stroke::new(1.0, t.border_subtle))
                .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if self.editing_name {
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 36.0).max(80.0);
                            let resp = styled_text_input(
                                ui,
                                t,
                                &mut self.name_draft,
                                "Seu nome",
                                false,
                                false,
                                w,
                            );
                            let enter =
                                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if icon_button(ui, t, Icon::Check, t.success, "Salvar").clicked()
                                || enter
                            {
                                self.save_name();
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            avatar_circle(ui, t, &self.profile.display_name, 28.0, Some(dot_col));
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&self.profile.display_name)
                                            .size(12.5)
                                            .strong()
                                            .color(t.text_primary),
                                    )
                                    .truncate(),
                                );
                                ui.label(
                                    RichText::new("Seu perfil")
                                        .size(10.0)
                                        .color(t.text_muted),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, t, Icon::Edit, t.text_secondary, "Alterar nome")
                                    .clicked()
                                {
                                    self.name_draft = self.profile.display_name.clone();
                                    self.editing_name = true;
                                }
                            });
                        });
                    }
                });
        });
    }

    fn render_connect_form_card(&mut self, ui: &mut egui::Ui, t: &ResolvedTheme) {
        surface_panel(ui, t, |ui| {
            let fw = ui.available_width();
            match self.connect_view {
                ConnectView::Host => {
                    field_label(ui, t, "Nome da sala");
                    styled_text_input(
                        ui,
                        t,
                        &mut self.room_name,
                        "Ex: Minecraft dos Amigos",
                        false,
                        false,
                        fw,
                    );
                    ui.add_space(12.0);

                    field_label(ui, t, "Senha de acesso (opcional)");
                    ui.horizontal(|ui| {
                        styled_text_input(
                            ui,
                            t,
                            &mut self.host_password,
                            "Deixe vazio para sala aberta",
                            !self.show_host_pass,
                            false,
                            (fw - 34.0).max(80.0),
                        );
                        let icon = if self.show_host_pass {
                            Icon::EyeOff
                        } else {
                            Icon::Eye
                        };
                        if icon_button(
                            ui,
                            t,
                            icon,
                            t.text_secondary,
                            "Mostrar/ocultar senha",
                        )
                        .clicked()
                        {
                            self.show_host_pass = !self.show_host_pass;
                        }
                    });
                    ui.add_space(10.0);

                    ui.checkbox(
                        &mut self.show_advanced,
                        RichText::new("Usar servidor relay próprio")
                            .size(12.0)
                            .color(t.text_secondary),
                    );
                    if self.show_advanced {
                        ui.add_space(6.0);
                        styled_text_input(
                            ui,
                            t,
                            &mut self.custom_relay,
                            "https://seu-relay.exemplo.com.",
                            false,
                            true,
                            fw,
                        );
                    }

                    ui.add_space(18.0);
                    if pill_button(
                        ui,
                        t,
                        Some(Icon::Plus),
                        "Criar rede virtual",
                        PillVariant::Primary,
                        Some(fw),
                        40.0,
                    )
                    .clicked()
                    {
                        self.start_host();
                    }
                }
                ConnectView::Join => {
                    field_label(ui, t, "Código de convite");
                    styled_text_input(
                        ui,
                        t,
                        &mut self.invite_input,
                        "flame://...",
                        false,
                        true,
                        fw,
                    );
                    ui.add_space(12.0);

                    field_label(ui, t, "Senha (se a sala exigir)");
                    ui.horizontal(|ui| {
                        styled_text_input(
                            ui,
                            t,
                            &mut self.join_password,
                            "Senha definida pelo host",
                            !self.show_join_pass,
                            false,
                            (fw - 34.0).max(80.0),
                        );
                        let icon = if self.show_join_pass {
                            Icon::EyeOff
                        } else {
                            Icon::Eye
                        };
                        if icon_button(
                            ui,
                            t,
                            icon,
                            t.text_secondary,
                            "Mostrar/ocultar senha",
                        )
                        .clicked()
                        {
                            self.show_join_pass = !self.show_join_pass;
                        }
                    });

                    ui.add_space(18.0);
                    if pill_button(
                        ui,
                        t,
                        Some(Icon::Link),
                        "Conectar na rede",
                        PillVariant::Primary,
                        Some(fw),
                        40.0,
                    )
                    .clicked()
                    {
                        self.start_join();
                    }
                }
            }
        });

        if let Some(err) = &self.form_error {
            ui.add_space(10.0);
            Frame::new()
                .fill(t.danger_bg)
                .stroke(Stroke::new(1.0, t.danger_border))
                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                        paint_icon(ui.painter(), r, Icon::Warning, t.danger);
                        ui.label(RichText::new(err).size(12.0).color(t.danger));
                    });
                });
        }
    }

    fn render_connect_view(&mut self, ui: &mut egui::Ui, t: &ResolvedTheme) {
        let total_w = ui.available_width();
        let gap = 28.0;
        let left_w = ((total_w - gap) * 0.56).clamp(340.0, 540.0);
        let right_w = (total_w - left_w - gap).max(240.0);

        ui.add_space(6.0);

        let header_rect = ui.available_rect_before_wrap();
        paint_flame_accent_strip(ui.painter(), header_rect, t);
        ui.add_space(12.0);

        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, ui.available_height()),
                Layout::top_down(Align::LEFT),
                |ui| {
                    if segmented_control(
                        ui,
                        t,
                        &mut self.connect_view,
                        &[
                            (ConnectView::Host, Some(Icon::Plus), "Criar Rede"),
                            (ConnectView::Join, Some(Icon::Link), "Entrar em Rede"),
                        ],
                    ) {
                        self.form_error = None;
                    }

                    ui.add_space(20.0);
                    let (title, subtitle) = match self.connect_view {
                        ConnectView::Host => (
                            "Criar rede virtual",
                            "Abra uma sala privada P2P e envie o convite para seus amigos entrarem sem configurar roteador.",
                        ),
                        ConnectView::Join => (
                            "Entrar em uma rede",
                            "Cole o código flame:// do host para entrar na mesma LAN virtual criptografada.",
                        ),
                    };
                    ui.label(
                        RichText::new(title)
                            .size(23.0)
                            .strong()
                            .color(t.text_primary),
                    );
                    ui.add_space(4.0);
                    ui.label(RichText::new(subtitle).size(13.0).color(t.text_secondary));
                    ui.add_space(20.0);

                    self.render_connect_form_card(ui, t);
                },
            );

            ui.add_space(gap);

            ui.allocate_ui_with_layout(
                Vec2::new(right_w, ui.available_height()),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.add_space(4.0);
                    section_header(ui, t, Icon::Gamepad, "Como jogar em 3 passos", None);
                    ui.add_space(12.0);
                    guide_step(ui, t, "1", "Crie uma rede ou cole o convite flame:// do host.");
                    ui.add_space(10.0);
                    guide_step(
                        ui,
                        t,
                        "2",
                        "O Flame Connect sobe a LAN 10.77.0.0/24 direto via QUIC criptografado.",
                    );
                    ui.add_space(10.0);
                    guide_step(
                        ui,
                        t,
                        "3",
                        "No Minecraft: Abrir para LAN ou Conexão Direta em 10.77.0.1.",
                    );

                    ui.add_space(24.0);

                    surface_panel(ui, t, |ui| {
                        section_header(
                            ui,
                            t,
                            Icon::Shield,
                            "Amigos registrados",
                            (!self.saved_friends.is_empty()).then_some(self.saved_friends.len()),
                        );
                        ui.add_space(10.0);
                        if self.saved_friends.is_empty() {
                            ui.label(
                                RichText::new(
                                    "Amigos que entrarem nas suas salas ganham IP fixo salvo apenas no seu PC.",
                                )
                                .size(12.0)
                                .color(t.text_muted),
                            );
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("home_saved_friends")
                                .max_height(190.0)
                                .show(ui, |ui| {
                                    for rec in &self.saved_friends {
                                        ui.horizontal(|ui| {
                                            avatar_circle(ui, t, &rec.display_name, 22.0, None);
                                            ui.label(
                                                RichText::new(&rec.display_name)
                                                    .size(12.5)
                                                    .strong()
                                                    .color(t.text_primary),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(rec.assigned_ip.to_string())
                                                            .monospace()
                                                            .size(11.0)
                                                            .color(t.accent_hover),
                                                    );
                                                },
                                            );
                                        });
                                        ui.add_space(6.0);
                                    }
                                });
                        }
                    });
                },
            );
        });
    }

    fn render_banners(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        snap: &RoomSnapshot,
    ) {
        if let RoomStatus::Error(err) = &snap.status {
            ui.add_space(8.0);
            Frame::new()
                .fill(t.danger_bg)
                .stroke(Stroke::new(1.0, t.danger_border))
                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                        paint_icon(ui.painter(), r, Icon::Warning, t.danger);
                        ui.label(RichText::new(err).size(12.0).color(t.danger));
                    });
                });
        }

        if let Some(ufw_cmd) = &snap.security.ufw_warning {
            ui.add_space(8.0);
            Frame::new()
                .fill(t.warning_bg)
                .stroke(Stroke::new(1.0, t.warning_border))
                .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                        paint_icon(ui.painter(), r, Icon::Warning, t.warning);
                        ui.label(
                            RichText::new(format!("UFW ativo: '{ufw_cmd}'"))
                                .size(11.5)
                                .color(t.warning),
                        );
                        if pill_button(
                            ui,
                            t,
                            Some(Icon::Copy),
                            "Copiar",
                            PillVariant::Secondary,
                            None,
                            22.0,
                        )
                        .clicked()
                        {
                            self.copy_text(ctx, "ufw", ufw_cmd, "Comando UFW copiado");
                        }
                    });
                });
        }
    }

    fn render_room_dashboard(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        snap: &RoomSnapshot,
    ) {
        let header_resp = Frame::new()
            .fill(t.bg_surface)
            .stroke(Stroke::new(1.0, t.border_subtle))
            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&snap.room_name)
                                    .size(19.0)
                                    .strong()
                                    .color(t.text_primary),
                            );
                            badge_pill(ui, snap.role.label(), t.accent_hover, t.accent_subtle);
                        });
                        ui.label(
                            RichText::new(format!(
                                "{} online • Host {} • Sub-rede 10.77.0.0/{}",
                                snap.peers.len(),
                                snap.host_ip,
                                snap.prefix_len
                            ))
                            .size(11.5)
                            .color(t.text_secondary),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !snap.invite_code.is_empty() {
                            let copied = self.is_copied("invite");
                            let (icon, label, variant) = if copied {
                                (Icon::Check, "Convite copiado", PillVariant::Success)
                            } else {
                                (Icon::Copy, "Copiar convite", PillVariant::Primary)
                            };
                            if pill_button(ui, t, Some(icon), label, variant, Some(138.0), 32.0)
                                .clicked()
                            {
                                self.copy_text(
                                    ctx,
                                    "invite",
                                    &snap.invite_code,
                                    "Código de convite copiado",
                                );
                            }

                            if ui.available_width() > 200.0 {
                                let preview = if snap.invite_code.len() > 26 {
                                    format!(
                                        "{}...{}",
                                        &snap.invite_code[..15],
                                        &snap.invite_code[snap.invite_code.len() - 6..]
                                    )
                                } else {
                                    snap.invite_code.clone()
                                };
                                Frame::new()
                                    .fill(t.bg_input)
                                    .stroke(Stroke::new(1.0, t.border_subtle))
                                    .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(preview)
                                                .monospace()
                                                .size(11.0)
                                                .color(t.text_secondary),
                                        );
                                    });
                            }
                        }
                    });
                });
            })
            .response;
        paint_flame_accent_strip(ui.painter(), header_resp.rect, t);

        self.render_banners(ui, ctx, t, snap);

        ui.add_space(14.0);

        let avail = ui.available_size();
        let col_gap = 16.0;
        let row_gap = 14.0;
        let left_w = ((avail.x - col_gap) * 0.52).max(320.0);
        let right_w = (avail.x - left_w - col_gap).max(280.0);

        let left_top_h = ((avail.y - row_gap) * 0.57).max(180.0);
        let left_bot_h = (avail.y - left_top_h - row_gap).max(140.0);

        let right_top_h = ((avail.y - row_gap) * 0.62).max(200.0);
        let right_bot_h = (avail.y - right_top_h - row_gap).max(140.0);

        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, avail.y),
                Layout::top_down(Align::LEFT),
                |ui| {
                    surface_panel_sized(ui, t, Vec2::new(left_w, left_top_h), |ui| {
                        section_header(
                            ui,
                            t,
                            Icon::Users,
                            "Membros da Rede",
                            Some(snap.peers.len()),
                        );
                        ui.add_space(8.0);
                        self.render_members_panel(ui, ctx, t, snap, false);
                    });

                    ui.add_space(row_gap);

                    surface_panel_sized(ui, t, Vec2::new(left_w, left_bot_h), |ui| {
                        self.render_bottom_left_panel(ui, ctx, t, snap, true);
                    });
                },
            );

            ui.add_space(col_gap);

            ui.allocate_ui_with_layout(
                Vec2::new(right_w, avail.y),
                Layout::top_down(Align::LEFT),
                |ui| {
                    let mut chat_actions = Vec::new();
                    surface_panel_sized(ui, t, Vec2::new(right_w, right_top_h), |ui| {
                        chat_actions = render_chat_panel(ui, t, &mut self.chat_state, snap);
                    });
                    self.dispatch_chat_actions(chat_actions);

                    ui.add_space(row_gap);

                    let mut file_action = None;
                    let max_mib = self.profile.network.clamped_max_file_size_mib();
                    surface_panel_sized(ui, t, Vec2::new(right_w, right_bot_h), |ui| {
                        file_action = render_files_panel(ui, t, snap, max_mib);
                    });
                    if let Some(fa) = file_action {
                        self.handle_files_action(fa);
                    }
                },
            );
        });
    }

    fn render_members_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        snap: &RoomSnapshot,
        compact_rows: bool,
    ) {
        egui::ScrollArea::vertical()
            .id_salt("unified_members")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for peer in &snap.peers {
                    let route_col = match peer.path {
                        ConnectionPath::Direct => t.success,
                        ConnectionPath::Relay => t.warning,
                        ConnectionPath::Unknown => t.text_muted,
                    };

                    let row_resp = Frame::new()
                        .fill(Color32::TRANSPARENT)
                        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                        .inner_margin(Margin::symmetric(4, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                avatar_circle(
                                    ui,
                                    t,
                                    &peer.name,
                                    if compact_rows { 26.0 } else { 30.0 },
                                    Some(route_col),
                                );

                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&peer.name)
                                                    .size(13.0)
                                                    .strong()
                                                    .color(t.text_primary),
                                            )
                                            .truncate(),
                                        );
                                        if peer.is_host {
                                            badge_pill(ui, "HOST", t.accent_hover, t.accent_subtle);
                                        } else if peer.is_self && !compact_rows {
                                            badge_pill(ui, "VOCÊ", t.text_secondary, t.bg_elevated);
                                        }
                                    });

                                    let ip_str = peer.virtual_ip.to_string();
                                    let ip_resp = ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(&ip_str)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(t.accent_hover),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_text("Clique para copiar IP");
                                    if ip_resp.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    if ip_resp.clicked() {
                                        self.copy_text(
                                            ctx,
                                            &ip_str,
                                            &ip_str,
                                            format!("IP {ip_str} copiado"),
                                        );
                                    }
                                });

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if snap.role == Role::Host && !peer.is_self {
                                        if icon_button(ui, t, Icon::Ban, t.danger, "Banir")
                                            .clicked()
                                        {
                                            if let Some(eng) = &self.engine {
                                                eng.send_command(EngineCommand::KickPeer {
                                                    ip: peer.virtual_ip,
                                                    ban: true,
                                                });
                                            }
                                        }
                                        if icon_button(
                                            ui,
                                            t,
                                            Icon::Kick,
                                            t.text_secondary,
                                            "Expulsar",
                                        )
                                        .clicked()
                                        {
                                            if let Some(eng) = &self.engine {
                                                eng.send_command(EngineCommand::KickPeer {
                                                    ip: peer.virtual_ip,
                                                    ban: false,
                                                });
                                            }
                                        }
                                    }

                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            signal_bars(ui, t, peer.rtt_ms, peer.path);
                                        });
                                        if !compact_rows {
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "↑{} ↓{}",
                                                            format_bytes(peer.tx_bytes),
                                                            format_bytes(peer.rx_bytes)
                                                        ))
                                                        .monospace()
                                                        .size(10.0)
                                                        .color(t.text_muted),
                                                    );
                                                },
                                            );
                                        }
                                    });
                                });
                            });
                        })
                        .response;

                    let y = row_resp.rect.bottom();
                    ui.painter().line_segment(
                        [
                            egui::pos2(row_resp.rect.left() + 4.0, y),
                            egui::pos2(row_resp.rect.right() - 4.0, y),
                        ],
                        Stroke::new(1.0, t.border_subtle),
                    );
                }

                if snap.peers.len() <= 1 && snap.status == RoomStatus::Online {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(
                            "Aguardando amigos — copie o convite acima para convidá-los.",
                        )
                        .size(12.0)
                        .color(t.text_muted),
                    );
                }
            });
    }

    fn render_bottom_left_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        snap: &RoomSnapshot,
        include_lan_tab: bool,
    ) {
        if snap.role != Role::Host && self.bottom_left_tab == BottomLeftTab::Registry {
            self.bottom_left_tab = if include_lan_tab {
                BottomLeftTab::Lan
            } else {
                BottomLeftTab::Logs
            };
        }
        if !include_lan_tab && self.bottom_left_tab == BottomLeftTab::Lan {
            self.bottom_left_tab = BottomLeftTab::Logs;
        }

        ui.horizontal(|ui| {
            if include_lan_tab {
                if snap.role == Role::Host {
                    segmented_control(
                        ui,
                        t,
                        &mut self.bottom_left_tab,
                        &[
                            (BottomLeftTab::Lan, Some(Icon::Gamepad), "Jogos LAN"),
                            (BottomLeftTab::Logs, Some(Icon::Activity), "Eventos"),
                            (BottomLeftTab::Registry, Some(Icon::Shield), "Registro"),
                        ],
                    );
                } else {
                    segmented_control(
                        ui,
                        t,
                        &mut self.bottom_left_tab,
                        &[
                            (BottomLeftTab::Lan, Some(Icon::Gamepad), "Jogos LAN"),
                            (BottomLeftTab::Logs, Some(Icon::Activity), "Eventos"),
                        ],
                    );
                }
            } else if snap.role == Role::Host {
                segmented_control(
                    ui,
                    t,
                    &mut self.bottom_left_tab,
                    &[
                        (BottomLeftTab::Logs, Some(Icon::Activity), "Eventos"),
                        (BottomLeftTab::Registry, Some(Icon::Shield), "Registro"),
                    ],
                );
            } else {
                section_header(ui, t, Icon::Activity, "Eventos da Rede", None);
            }

            if snap.role == Role::Host
                && self.bottom_left_tab != BottomLeftTab::Lan
                && ui.available_width() > 110.0
            {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Bloq: {} • Ban: {}",
                            snap.security.blocked_attempts, snap.security.banned_count
                        ))
                        .monospace()
                        .size(10.0)
                        .color(t.text_muted),
                    );
                });
            }
        });

        ui.add_space(8.0);

        match self.bottom_left_tab {
            BottomLeftTab::Lan => self.render_lan_panel(ui, ctx, t, snap),
            BottomLeftTab::Logs => {
                egui::ScrollArea::vertical()
                    .id_salt("unified_logs")
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &snap.logs {
                            ui.label(
                                RichText::new(line)
                                    .monospace()
                                    .size(11.0)
                                    .color(t.text_secondary),
                            );
                        }
                    });
            }
            BottomLeftTab::Registry => {
                if snap.host_registry.is_empty() {
                    ui.label(
                        RichText::new("Nenhum amigo registrado no seu PC ainda.")
                            .size(12.0)
                            .color(t.text_muted),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("unified_registry")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for rec in &snap.host_registry {
                                let short: String = rec.endpoint_id.chars().take(8).collect();
                                ui.horizontal(|ui| {
                                    avatar_circle(ui, t, &rec.display_name, 22.0, None);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&rec.display_name)
                                                .size(12.0)
                                                .strong()
                                                .color(t.text_primary),
                                        )
                                        .truncate(),
                                    );
                                    ui.label(
                                        RichText::new(rec.assigned_ip.to_string())
                                            .monospace()
                                            .size(11.0)
                                            .color(t.accent_hover),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!("{}x • #{short}", rec.connections))
                                                .monospace()
                                                .size(10.5)
                                                .color(t.text_muted),
                                        );
                                    });
                                });
                                ui.add_space(5.0);
                            }
                        });
                }
            }
        }
    }

    fn render_lan_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        t: &ResolvedTheme,
        snap: &RoomSnapshot,
    ) {
        if snap.lan_worlds.is_empty() {
            ui.label(
                RichText::new("Nenhum mundo LAN detectado ainda.")
                    .size(12.5)
                    .color(t.text_secondary),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("• Minecraft Java: Esc → Abrir para LAN (detecção automática)")
                    .size(11.5)
                    .color(t.text_muted),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let host_ip = snap.host_ip.to_string();
                ui.label(
                    RichText::new(format!("• Conexão Direta: {host_ip}:<porta>"))
                        .monospace()
                        .size(11.5)
                        .color(t.text_muted),
                );
                if pill_button(
                    ui,
                    t,
                    Some(Icon::Copy),
                    "Copiar IP",
                    PillVariant::Secondary,
                    None,
                    24.0,
                )
                .clicked()
                {
                    self.copy_text(ctx, "host-ip-lan", &host_ip, format!("IP {host_ip} copiado"));
                }
            });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("unified_lan")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for w in &snap.lan_worlds {
                        let addr = format!("{}:{}", w.owner_ip, w.remote_port);
                        Frame::new()
                            .fill(t.bg_elevated)
                            .stroke(Stroke::new(1.0, t.border_subtle))
                            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let (r, _) =
                                        ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                    ui.painter().circle_filled(r.center(), 4.0, t.success);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&w.motd)
                                                    .size(12.5)
                                                    .strong()
                                                    .color(t.text_primary),
                                            )
                                            .truncate(),
                                        );
                                        ui.label(
                                            RichText::new(format!("{} • {addr}", w.owner_name))
                                                .monospace()
                                                .size(11.0)
                                                .color(t.text_secondary),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let key = format!("lan-{addr}");
                                        let copied = self.is_copied(&key);
                                        let (ic, lbl, var) = if copied {
                                            (Icon::Check, "Copiado", PillVariant::Success)
                                        } else {
                                            (Icon::Copy, "Copiar", PillVariant::Secondary)
                                        };
                                        if pill_button(ui, t, Some(ic), lbl, var, None, 26.0)
                                            .clicked()
                                        {
                                            self.copy_text(
                                                ctx,
                                                &key,
                                                &addr,
                                                format!("Endereço {addr} copiado"),
                                            );
                                        }
                                    });
                                });
                            });
                        ui.add_space(6.0);
                    }
                });
        }

        if let Some(note) = &snap.mc_bridge_note {
            ui.add_space(6.0);
            ui.label(RichText::new(note).size(11.0).color(t.warning));
        }
    }
}
