//! The editor: a big qr code, the address to type, how many phones are playing
//! and one line about the network. Dark on light, inverted in dark mode. No
//! colours, no gradients.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nih_plug::prelude::Editor;
use nih_plug_egui::egui::{self, Color32, RichText, Sense, Vec2};
use nih_plug_egui::{create_egui_editor, EguiState};

use crate::state::Shared;

struct Palette {
    bg: Color32,
    fg: Color32,
    mid: Color32,
    dim: Color32,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: Color32::from_rgb(0x0e, 0x0e, 0x0e),
            fg: Color32::from_rgb(0xe9, 0xe9, 0xe9),
            mid: Color32::from_rgb(0x8a, 0x8a, 0x8a),
            dim: Color32::from_rgb(0x6f, 0x6f, 0x6f),
        }
    } else {
        Palette {
            bg: Color32::from_rgb(0xf4, 0xf4, 0xf2),
            fg: Color32::from_rgb(0x14, 0x14, 0x14),
            mid: Color32::from_rgb(0x5f, 0x5f, 0x5f),
            dim: Color32::from_rgb(0x5f, 0x5f, 0x5f),
        }
    }
}

struct Qr {
    url: String,
    width: usize,
    modules: Vec<bool>,
}

struct UiState {
    shared: Arc<Shared>,
    qr: Mutex<Option<Qr>>,
    dark: bool,
    checked: Instant,
}

impl UiState {
    fn refresh_theme(&mut self) {
        if self.checked.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.checked = Instant::now();
        self.dark = os_is_dark();
    }

    fn qr(&self, url: &str) -> Option<std::sync::MutexGuard<'_, Option<Qr>>> {
        let mut cache = self.qr.lock().ok()?;
        let stale = cache.as_ref().map(|q| q.url != url).unwrap_or(true);
        if stale {
            *cache = build_qr(url);
        }
        Some(cache)
    }
}

fn build_qr(url: &str) -> Option<Qr> {
    let code = qrcode::QrCode::new(url.as_bytes()).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    let modules = colors.iter().map(|c| *c == qrcode::Color::Dark).collect();
    Some(Qr {
        url: url.to_string(),
        width,
        modules,
    })
}

#[cfg(windows)]
fn os_is_dark() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .and_then(|key| key.get_value::<u32, _>("AppsUseLightTheme"))
        .map(|light| light == 0)
        .unwrap_or(true)
}

#[cfg(not(windows))]
fn os_is_dark() -> bool {
    true
}

pub fn create(shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    let state = EguiState::from_size(400, 520);
    let ui_state = UiState {
        shared,
        qr: Mutex::new(None),
        dark: os_is_dark(),
        checked: Instant::now(),
    };

    create_egui_editor(
        state,
        ui_state,
        |_ctx, _state| {},
        |ctx, _setter, state| {
            state.refresh_theme();
            let p = palette(state.dark);

            let mut visuals = if state.dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            };
            visuals.panel_fill = p.bg;
            visuals.window_fill = p.bg;
            visuals.override_text_color = Some(p.fg);
            ctx.set_visuals(visuals);

            let busy = state.shared.port_busy.load(Ordering::SeqCst);
            let phones = state.shared.phones();
            let url = state.shared.address.lock().unwrap().clone();

            // the phone count changes without a click, so repaint twice a second
            ctx.request_repaint_after(Duration::from_millis(500));

            egui::CentralPanel::default().show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(18.0);

                    let height_left = (ui.available_height() - 126.0).max(140.0);
                    let side = ui.available_width().min(height_left).max(140.0);

                    if busy || url.is_empty() {
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::splat(side),
                            Sense::hover(),
                        );
                        ui.painter().rect_filled(rect, 0.0, p.bg);
                    } else if let Some(cache) = state.qr(&url) {
                        if let Some(qr) = cache.as_ref() {
                            draw_qr(ui, qr, side, &p);
                        }
                    }

                    ui.add_space(22.0);
                    if busy {
                        ui.label(
                            RichText::new("another instance owns the port")
                                .size(12.0)
                                .color(p.mid),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("close the other plug-in window to use this one")
                                .size(10.0)
                                .color(p.dim),
                        );
                    } else {
                        ui.label(
                            RichText::new(if url.is_empty() {
                                "starting".to_string()
                            } else {
                                url.clone()
                            })
                            .size(14.0)
                            .color(p.fg),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(phones_text(phones))
                                .size(11.0)
                                .color(p.mid),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("only your LAN, no account, nothing leaves your network")
                                .size(9.0)
                                .color(p.dim),
                        );
                    }
                });
            });
        },
    )
}

fn phones_text(phones: usize) -> String {
    match phones {
        0 => "no phone connected".to_string(),
        1 => "1 phone connected".to_string(),
        n => format!("{n} phones connected"),
    }
}

fn draw_qr(ui: &mut egui::Ui, qr: &Qr, side: f32, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, p.bg);

    if qr.width == 0 {
        return;
    }
    let module = (side / qr.width as f32).floor().max(1.0);
    let used = module * qr.width as f32;
    let origin = rect.min + Vec2::splat((side - used) * 0.5);

    for y in 0..qr.width {
        for x in 0..qr.width {
            if !qr.modules[y * qr.width + x] {
                continue;
            }
            let min = origin + Vec2::new(x as f32 * module, y as f32 * module);
            painter.rect_filled(
                egui::Rect::from_min_size(min, Vec2::splat(module)),
                0.0,
                p.fg,
            );
        }
    }
}
