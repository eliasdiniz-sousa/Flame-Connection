use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::core::state::{ChatEntry, ChatReplyPreview, RoomSnapshot};
use crate::ui::files_panel::{render_inline_attachment, FilesAction};
use crate::ui::icons::{paint_icon, Icon};
use crate::ui::theme::{self, ResolvedTheme};
use crate::ui::widgets::{
    avatar_circle, icon_button, pill_button, section_header, styled_text_input, PillVariant,
};

const QUICK_REACTIONS: &[&str] = &["+1", "GG", "OK"];

#[derive(Default)]
pub struct ChatUiState {
    pub input: String,
    pub reply_to: Option<ChatReplyPreview>,
    is_typing_active: bool,
    last_typing_sent: Option<Instant>,
    last_edit_at: Option<Instant>,
}

#[derive(Debug, Clone)]
pub enum ChatAction {
    Send { text: String, reply_to: Option<u64> },
    React { msg_id: u64, reaction: String },
    SetTyping(bool),
    AttachFile,
    DownloadFile(u64),
    OpenFolder(PathBuf),
}

pub fn render_chat_panel(
    ui: &mut Ui,
    t: &ResolvedTheme,
    state: &mut ChatUiState,
    snap: &RoomSnapshot,
) -> Vec<ChatAction> {
    let mut actions = Vec::new();

    let avail_w = ui.available_width();
    ui.horizontal(|ui| {
        section_header(ui, t, Icon::Chat, "Chat da Sala", None);
        if avail_w >= 360.0 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new("Arraste arquivos para enviar")
                        .size(10.5)
                        .color(t.text_muted),
                );
            });
        }
    });

    ui.add_space(6.0);

    let typing_h = if snap.typing_peers.is_empty() { 0.0 } else { 18.0 };
    let reply_h = if state.reply_to.is_some() { 32.0 } else { 0.0 };
    let composer_h = 40.0;
    let feed_h = (ui.available_height() - typing_h - reply_h - composer_h - 10.0).max(90.0);

    let self_ip = snap.virtual_ip.unwrap_or(Ipv4Addr::UNSPECIFIED);

    egui::ScrollArea::vertical()
        .id_salt("refined_room_chat")
        .max_height(feed_h)
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            if snap.chat.is_empty() {
                ui.add_space(18.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Nenhuma mensagem ainda.")
                            .size(12.5)
                            .color(t.text_muted),
                    );
                    ui.label(
                        RichText::new("Combine o jogo ou arraste mods e mapas direto para cá.")
                            .size(11.0)
                            .color(t.text_muted),
                    );
                });
                return;
            }

            let mut prev_sender: Option<&str> = None;
            for entry in &snap.chat {
                if entry.is_system {
                    prev_sender = None;
                    render_system_entry(ui, t, entry);
                    ui.add_space(4.0);
                    continue;
                }

                let grouped = prev_sender == Some(entry.sender.as_str()) && entry.reply_to.is_none();
                prev_sender = Some(entry.sender.as_str());

                if !grouped {
                    ui.add_space(6.0);
                }

                render_user_entry(ui, t, entry, grouped, snap, self_ip, state, &mut actions);
            }
        });

    if !snap.typing_peers.is_empty() {
        ui.add_space(3.0);
        let text = match snap.typing_peers.as_slice() {
            [a] => format!("{a} está digitando..."),
            [a, b] => format!("{a} e {b} estão digitando..."),
            [a, b, rest @ ..] => format!("{a}, {b} e mais {} estão digitando...", rest.len()),
            [] => String::new(),
        };
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let (r, _) = ui.allocate_exact_size(Vec2::new(6.0, 6.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 2.5, t.accent_hover);
            ui.label(
                RichText::new(text)
                    .size(11.0)
                    .italics()
                    .color(t.text_secondary),
            );
        });
    }

    if let Some(reply) = state.reply_to.clone() {
        ui.add_space(4.0);
        let frame_resp = Frame::new()
            .fill(t.bg_elevated)
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Respondendo a {}", reply.sender))
                            .size(11.0)
                            .strong()
                            .color(t.accent_hover),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("— {}", reply.snippet))
                                .size(11.0)
                                .color(t.text_muted),
                        )
                        .truncate(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, t, Icon::Close, t.text_secondary, "Cancelar resposta")
                            .clicked()
                        {
                            state.reply_to = None;
                        }
                    });
                });
            })
            .response;

        let bar = Rect::from_min_size(
            Pos2::new(frame_resp.rect.left(), frame_resp.rect.top() + 3.0),
            Vec2::new(2.5, frame_resp.rect.height() - 6.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), t.accent_primary);
    }

    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            if icon_button(
                ui,
                t,
                Icon::Paperclip,
                t.text_secondary,
                "Anexar documento",
            )
            .clicked()
            {
                actions.push(ChatAction::AttachFile);
            }

            let compact_composer = ui.available_width() < 340.0;
            let send_w = if compact_composer { 38.0 } else { 78.0 };
            let input_w = (ui.available_width() - send_w - 14.0).max(80.0);
            let resp = styled_text_input(
                ui,
                t,
                &mut state.input,
                "Mensagem...",
                false,
                false,
                input_w,
            );

            let now = Instant::now();
            if resp.changed() {
                state.last_edit_at = Some(now);
                let non_empty = !state.input.trim().is_empty();
                if non_empty {
                    let should_refresh = !state.is_typing_active
                        || state
                            .last_typing_sent
                            .is_none_or(|ts| ts.elapsed() > Duration::from_millis(2400));
                    if should_refresh {
                        state.is_typing_active = true;
                        state.last_typing_sent = Some(now);
                        actions.push(ChatAction::SetTyping(true));
                    }
                } else if state.is_typing_active {
                    state.is_typing_active = false;
                    actions.push(ChatAction::SetTyping(false));
                }
            } else if state.is_typing_active
                && state
                    .last_edit_at
                    .is_some_and(|ts| ts.elapsed() > Duration::from_secs(3))
            {
                state.is_typing_active = false;
                actions.push(ChatAction::SetTyping(false));
            }

            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let send_clicked = if compact_composer {
                pill_button(
                    ui,
                    t,
                    Some(Icon::Send),
                    "",
                    PillVariant::Primary,
                    Some(36.0),
                    32.0,
                )
                .on_hover_text("Enviar")
                .clicked()
            } else {
                pill_button(
                    ui,
                    t,
                    Some(Icon::Send),
                    "Enviar",
                    PillVariant::Primary,
                    Some(74.0),
                    32.0,
                )
                .clicked()
            };

            if (send_clicked || enter) && !state.input.trim().is_empty() {
                let text = state.input.trim().to_string();
                let reply_id = state.reply_to.take().map(|r| r.id);
                state.input.clear();
                if state.is_typing_active {
                    state.is_typing_active = false;
                    actions.push(ChatAction::SetTyping(false));
                }
                actions.push(ChatAction::Send {
                    text,
                    reply_to: reply_id,
                });
                resp.request_focus();
            }
        });
    });

    actions
}

fn render_system_entry(ui: &mut Ui, t: &ResolvedTheme, entry: &ChatEntry) {
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(
            RichText::new(&entry.timestamp)
                .monospace()
                .size(10.0)
                .color(t.text_muted),
        );
        ui.label(RichText::new(&entry.text).size(11.0).color(t.text_muted));
    });
}

#[allow(clippy::too_many_arguments)]
fn render_user_entry(
    ui: &mut Ui,
    t: &ResolvedTheme,
    entry: &ChatEntry,
    grouped: bool,
    snap: &RoomSnapshot,
    self_ip: Ipv4Addr,
    state: &mut ChatUiState,
    actions: &mut Vec<ChatAction>,
) {
    let row_id = ui.make_persistent_id(("chat_msg", entry.id, &entry.timestamp, &entry.text));
    let was_hovered = ui
        .ctx()
        .memory(|m| m.data.get_temp::<bool>(row_id))
        .unwrap_or(false);

    let bg = if was_hovered {
        t.hover_row_bg()
    } else {
        Color32::TRANSPARENT
    };

    let row_resp = Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .inner_margin(Margin::symmetric(6, if grouped { 2 } else { 4 }))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                if grouped {
                    ui.add_space(26.0);
                } else {
                    avatar_circle(ui, t, &entry.sender, 26.0, None);
                }

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.set_width(ui.available_width());

                    if !grouped || was_hovered {
                        ui.horizontal(|ui| {
                            if !grouped {
                                let (_, fg) = t.avatar_colors(&entry.sender);
                                ui.label(
                                    RichText::new(&entry.sender)
                                        .size(12.5)
                                        .strong()
                                        .color(fg),
                                );
                                ui.label(
                                    RichText::new(&entry.timestamp)
                                        .monospace()
                                        .size(10.0)
                                        .color(t.text_muted),
                                );
                            }

                            if was_hovered && entry.id > 0 {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    for &tag in QUICK_REACTIONS.iter().rev() {
                                        if quick_react_chip(ui, t, tag) {
                                            actions.push(ChatAction::React {
                                                msg_id: entry.id,
                                                reaction: tag.to_string(),
                                            });
                                        }
                                    }
                                    if reply_chip(ui, t) {
                                        let snippet: String =
                                            entry.text.chars().take(60).collect();
                                        state.reply_to = Some(ChatReplyPreview {
                                            id: entry.id,
                                            sender: entry.sender.clone(),
                                            snippet,
                                        });
                                    }
                                });
                            }
                        });
                    }

                    if let Some(rep) = &entry.reply_to {
                        let q_resp = Frame::new()
                            .fill(t.bg_elevated)
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("@{}", rep.sender))
                                            .size(10.5)
                                            .strong()
                                            .color(t.accent_hover),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&rep.snippet)
                                                .size(10.5)
                                                .color(t.text_muted),
                                        )
                                        .truncate(),
                                    );
                                });
                            })
                            .response;
                        let bar = Rect::from_min_size(
                            Pos2::new(q_resp.rect.left(), q_resp.rect.top() + 2.0),
                            Vec2::new(2.0, q_resp.rect.height() - 4.0),
                        );
                        ui.painter()
                            .rect_filled(bar, CornerRadius::same(1), t.accent_primary);
                    }

                    if !entry.text.is_empty() {
                        ui.label(
                            RichText::new(&entry.text)
                                .size(13.0)
                                .color(t.text_primary),
                        );
                    }

                    if let Some(fid) = entry.attachment_id {
                        if let Some(file) = snap.shared_files.iter().find(|f| f.file_id == fid) {
                            ui.add_space(2.0);
                            let is_own = file.owner_ip == self_ip;
                            if let Some(fa) = render_inline_attachment(ui, t, file, is_own) {
                                match fa {
                                    FilesAction::Download(id) => {
                                        actions.push(ChatAction::DownloadFile(id));
                                    }
                                    FilesAction::OpenFolder(p) => {
                                        actions.push(ChatAction::OpenFolder(p));
                                    }
                                    FilesAction::PickAndShare => {}
                                }
                            }
                        }
                    }

                    if !entry.reactions.is_empty() && entry.id > 0 {
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                            for (tag, users) in &entry.reactions {
                                if users.is_empty() {
                                    continue;
                                }
                                let i_reacted = users.iter().any(|u| u == &snap.peer_name);
                                let tip = users.join(", ");
                                if reaction_pill(ui, t, tag, users.len(), i_reacted, &tip) {
                                    actions.push(ChatAction::React {
                                        msg_id: entry.id,
                                        reaction: tag.clone(),
                                    });
                                }
                            }
                        });
                    }
                });
            });
        })
        .response;

    let hovered_now = row_resp.hovered() || ui.rect_contains_pointer(row_resp.rect);
    ui.ctx()
        .memory_mut(|m| m.data.insert_temp(row_id, hovered_now));
}

fn quick_react_chip(ui: &mut Ui, t: &ResolvedTheme, tag: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 18.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let bg = if resp.hovered() {
        t.bg_hover
    } else {
        t.bg_elevated
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_PILL), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_PILL),
        Stroke::new(1.0, t.border_subtle),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        tag,
        egui::FontId::monospace(9.5),
        t.text_secondary,
    );
    resp.on_hover_text(format!("Reagir com {tag}")).clicked()
}

fn reply_chip(ui: &mut Ui, t: &ResolvedTheme) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(22.0, 18.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let bg = if resp.hovered() {
        t.bg_hover
    } else {
        t.bg_elevated
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_PILL), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_PILL),
        Stroke::new(1.0, t.border_subtle),
        StrokeKind::Inside,
    );
    let ir = Rect::from_center_size(rect.center(), Vec2::splat(11.0));
    paint_icon(ui.painter(), ir, Icon::Reply, t.text_secondary);
    resp.on_hover_text("Responder").clicked()
}

fn reaction_pill(
    ui: &mut Ui,
    t: &ResolvedTheme,
    tag: &str,
    count: usize,
    active: bool,
    tooltip: &str,
) -> bool {
    let label = format!("{tag} {count}");
    let font = egui::FontId::monospace(10.5);
    let galley = ui.painter().layout_no_wrap(label, font, Color32::WHITE);
    let w = galley.size().x + 14.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 20.0), Sense::click());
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
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_PILL), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_PILL),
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

    resp.on_hover_text(tooltip).clicked()
}
