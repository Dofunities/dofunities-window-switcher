mod class_portraits;
mod shortcut_capture;
mod tray;

use crate::backend::{Command, Control, Mode, Update};
use crate::shortcuts::{Action, Config, DEFAULT_SETTINGS, Settings};
use crate::window_title::{account_name, character_from_title};
use class_portraits::ClassPortraits;
use eframe::egui::{
    self, Align, Align2, Button, Color32 as Color, CornerRadius, FontData, FontFamily, FontId,
    Frame, Layout, Margin, Painter, Pos2, Rect, RichText, Shape, Stroke, Ui, Vec2, vec2,
};
use egui_material_icons::icons::{
    ICON_CHECK_CIRCLE, ICON_DASHBOARD, ICON_DRAG_INDICATOR, ICON_ERROR, ICON_GROUP, ICON_GROUP_ADD,
    ICON_HOURGLASS, ICON_INFO, ICON_KEYBOARD_ARROW_RIGHT, ICON_LOGOUT, ICON_MINIMIZE, ICON_PAUSE,
    ICON_PLAY_ARROW, ICON_SAVE, ICON_SETTINGS, ICON_SYSTEM_UPDATE_ALT, ICON_UNDO, ICON_WARNING,
    ICON_WINDOW_CLOSED,
};
use shortcut_capture::{Device, Target, read_input};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::Duration;

pub(crate) const APP_TITLE: &str = "Dofunities - Gestionnaire de fenêtres";
const BG: Color = Color::from_rgb(19, 30, 25);
const PANEL: Color = Color::from_rgb(29, 45, 37);
const CARD: Color = Color::from_rgb(36, 54, 44);
const LINE: Color = Color::from_rgb(76, 96, 76);
const TEXT: Color = Color::from_rgb(248, 240, 216);
const MUTED: Color = Color::from_rgb(190, 202, 177);
const GOLD: Color = Color::from_rgb(236, 195, 110);
const GREEN: Color = Color::from_rgb(192, 221, 130);
const RED: Color = Color::from_rgb(255, 179, 150);
const INK: Color = Color::from_rgb(39, 55, 39);
/// Espacement uniforme entre les cartes et autour d’elles.
const GAP: f32 = 16.0;
/// Durée d’affichage de la confirmation de copie des invitations.
const COPIED_SNACKBAR_SECONDS: f64 = 5.0;
#[cfg(target_os = "macos")]
const PASTE_INSTRUCTION: &str = "Collez-les dans le tchat Dofus du chef avec Cmd+V, puis Entrée.";
#[cfg(not(target_os = "macos"))]
const PASTE_INSTRUCTION: &str = "Collez-les dans le tchat Dofus du chef avec Ctrl+V, puis Entrée.";

pub fn run(
    path: PathBuf,
    contents: &str,
    first_run: bool,
    #[cfg(windows)] mut instance: crate::instance::Instance,
) -> Result<(), String> {
    let defaults = Settings::parse(DEFAULT_SETTINGS)
        .map_err(|error| format!("Configuration par défaut invalide : {error}"))?;
    let (settings, form_error, repair_file) = match Settings::parse(contents) {
        Ok(settings) => (settings, None, false),
        Err(error) => (
            defaults.clone(),
            Some(format!(
                "Fichier de configuration illisible. Enregistrer remplacera le contenu par les valeurs affichées. {error}"
            )),
            true,
        ),
    };
    let (config, form_error) = match settings.compile() {
        Ok(config) => (config, form_error),
        Err(error) => (
            defaults
                .compile()
                .map_err(|error| format!("Raccourcis par défaut invalides : {error}"))?,
            Some(error),
        ),
    };
    let icon = image::load_from_memory(include_bytes!("../assets/app-icon.png"))
        .map_err(|error| format!("Impossible de charger l’icône : {error}"))?
        .into_rgba8();
    let (icon_width, icon_height) = icon.dimensions();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1080.0, 770.0])
            .with_min_inner_size([760.0, 540.0])
            .with_icon(egui::IconData {
                rgba: icon.into_raw(),
                width: icon_width,
                height: icon_height,
            }),
        ..Default::default()
    };
    eframe::run_native(
        APP_TITLE,
        options,
        Box::new(move |cc| {
            set_theme(&cc.egui_ctx);
            #[cfg(windows)]
            {
                let ctx = cc.egui_ctx.clone();
                instance.listen(move || {
                    let id = egui::ViewportId::ROOT;
                    ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
                    ctx.request_repaint_of(id);
                })?;
            }
            let interface = Interface::new(
                path,
                settings,
                config,
                form_error,
                repair_file,
                first_run,
                &cc.egui_ctx,
            )?;
            #[cfg(windows)]
            let interface = {
                let mut interface = interface;
                interface.instance_guard = Some(instance);
                interface
            };
            Ok(Box::new(interface))
        }),
    )
    .map_err(|error| format!("Impossible d’ouvrir l’interface : {error}"))
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "indicateurs d’interface indépendants, non mutuellement exclusifs"
)]
struct Interface {
    path: PathBuf,
    saved: Settings,
    draft: Settings,
    repair_file: bool,
    first_run: bool,
    form_error: Option<String>,
    notification: Option<&'static str>,
    /// Instant (en secondes, horloge egui) jusqu'auquel la confirmation de copie reste affichée.
    copied_until: Option<f64>,
    foreground_restricted: bool,
    warning: Option<String>,
    accessibility_blocked: bool,
    commands: Sender<Command>,
    updates: Receiver<Update>,
    worker: Option<JoinHandle<()>>,
    listener: ListenerState,
    pending: bool,
    scanned: bool,
    windows: Vec<(usize, String)>,
    portraits: ClassPortraits,
    capture: Option<Capture>,
    software_update: SoftwareUpdate,
    software_update_rx: Option<Receiver<UpdateResult>>,
    tray: Option<tray::Tray>,
    quitting: bool,
    close_confirmation_open: bool,
    close_all_pending: bool,
    close_error: Option<String>,
    #[cfg(windows)]
    #[allow(
        dead_code,
        reason = "jamais lu : conservé pour libérer le verrou d’instance unique via Drop"
    )]
    instance_guard: Option<crate::instance::Instance>,
}

/// État du service d’écoute des raccourcis, tel que connu de l’interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListenerState {
    /// Le service de détection s’est arrêté : aucune commande ne peut plus aboutir.
    Unavailable,
    Paused,
    Active,
}

impl ListenerState {
    fn is_available(self) -> bool {
        self != Self::Unavailable
    }

    fn is_active(self) -> bool {
        self == Self::Active
    }
}

enum SoftwareUpdate {
    Checking,
    Available(crate::updater::Available),
    Installing,
    Installed,
    Failed(String),
    Current,
    Unavailable,
}

enum UpdateResult {
    Checked(Result<Option<crate::updater::Available>, String>),
    Installed(Result<(), String>),
}

struct Capture {
    target: Target,
    resume: bool,
    error: Option<&'static str>,
    #[cfg(windows)]
    keys: [bool; 256],
}

impl Interface {
    fn new(
        path: PathBuf,
        settings: Settings,
        config: Config,
        form_error: Option<String>,
        repair_file: bool,
        first_run: bool,
        ctx: &egui::Context,
    ) -> std::io::Result<Self> {
        let tray = tray::Tray::new(ctx).map_err(std::io::Error::other)?;
        let (commands, command_rx) = mpsc::channel();
        let (update_tx, updates) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("dofus-windows".into())
            .spawn(move || {
                let control = Control {
                    commands: command_rx,
                    updates: update_tx,
                };
                if let Err(error) = crate::platform::run(config, Mode::Gui(&control)) {
                    let _ = control.updates.send(Update::Failed(error));
                }
            })?;
        let mut interface = Self {
            path,
            saved: settings.clone(),
            draft: settings,
            repair_file,
            first_run,
            form_error,
            notification: None,
            copied_until: None,
            foreground_restricted: false,
            warning: None,
            accessibility_blocked: false,
            commands,
            updates,
            worker: Some(worker),
            listener: ListenerState::Paused,
            pending: false,
            scanned: false,
            windows: Vec::new(),
            portraits: ClassPortraits::load(ctx),
            capture: None,
            software_update: SoftwareUpdate::Checking,
            software_update_rx: None,
            tray: Some(tray),
            quitting: false,
            close_confirmation_open: false,
            close_all_pending: false,
            close_error: None,
            #[cfg(windows)]
            instance_guard: None,
        };
        interface.start_on_launch();
        interface.check_software_update(ctx);
        Ok(interface)
    }

    fn check_software_update(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("update-check".into())
            .spawn(move || {
                let result = crate::updater::check();
                let _ = tx.send(UpdateResult::Checked(result));
                ctx.request_repaint();
            }) {
            Ok(_) => self.software_update_rx = Some(rx),
            Err(error) => {
                eprintln!("Vérification des mises à jour impossible : {error}");
                self.software_update = SoftwareUpdate::Unavailable;
            }
        }
    }

    fn install_software_update(&mut self, ctx: &egui::Context, update: crate::updater::Available) {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("update-install".into())
            .spawn(move || {
                let result = crate::updater::install(&update);
                let _ = tx.send(UpdateResult::Installed(result));
                ctx.request_repaint();
            }) {
            Ok(_) => {
                self.software_update = SoftwareUpdate::Installing;
                self.software_update_rx = Some(rx);
            }
            Err(error) => self.software_update = SoftwareUpdate::Failed(error.to_string()),
        }
    }

    fn receive_software_update(&mut self) {
        let Some(rx) = &self.software_update_rx else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                let error = "Le service de mise à jour s’est arrêté.";
                self.software_update = if matches!(self.software_update, SoftwareUpdate::Checking) {
                    eprintln!("Vérification des mises à jour impossible : {error}");
                    SoftwareUpdate::Unavailable
                } else {
                    SoftwareUpdate::Failed(error.into())
                };
                self.software_update_rx = None;
                return;
            }
        };
        self.software_update_rx = None;
        self.software_update = match result {
            UpdateResult::Checked(Ok(Some(update))) => SoftwareUpdate::Available(update),
            UpdateResult::Checked(Ok(None)) => SoftwareUpdate::Current,
            UpdateResult::Installed(Ok(())) => SoftwareUpdate::Installed,
            UpdateResult::Checked(Err(error)) => {
                eprintln!("Vérification des mises à jour impossible : {error}");
                SoftwareUpdate::Unavailable
            }
            UpdateResult::Installed(Err(error)) => SoftwareUpdate::Failed(error),
        };
    }

    fn software_update_banner(&mut self, ui: &mut Ui) {
        match &self.software_update {
            SoftwareUpdate::Available(update) => {
                let update = update.clone();
                if software_update_card(ui, &update) {
                    self.install_software_update(ui.ctx(), update);
                }
            }
            SoftwareUpdate::Installing => {
                ui.label("Téléchargement et installation de la mise à jour…");
            }
            SoftwareUpdate::Installed => {
                ui.label(
                    RichText::new("Mise à jour installée. Fermez puis relancez Dofunities.")
                        .color(GREEN),
                );
            }
            SoftwareUpdate::Failed(error) => {
                warning_frame().show(ui, |ui| {
                    ui.horizontal(|ui| warning_text(ui, &format!("Mise à jour : {error}")));
                });
            }
            SoftwareUpdate::Checking | SoftwareUpdate::Current | SoftwareUpdate::Unavailable => {}
        }
    }

    fn show_copied(&mut self, ctx: &egui::Context) {
        self.copied_until = Some(ctx.input(|input| input.time) + COPIED_SNACKBAR_SECONDS);
    }

    fn copied_snackbar(&mut self, ctx: &egui::Context) {
        let Some(until) = self.copied_until else {
            return;
        };
        let remaining = until - ctx.input(|input| input.time);
        if remaining <= 0.0 {
            self.copied_until = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
        egui::Area::new(egui::Id::unique("copied_snackbar"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -76.0))
            .interactable(false)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(10)
                    .inner_margin(Margin::symmetric(16, 12))
                    .shadow(egui::Shadow {
                        offset: [0, 4],
                        blur: 16,
                        spread: 0,
                        color: Color::from_black_alpha(96),
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(icon(ICON_CHECK_CIRCLE, GREEN).size(20.0));
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Invitations copiées").color(TEXT).strong());
                                ui.label(RichText::new(PASTE_INSTRUCTION).size(13.0).color(MUTED));
                            });
                        });
                    });
            });
    }

    fn start_on_launch(&mut self) {
        if !self.first_run && self.form_error.is_none() && !self.repair_file {
            match self.saved.compile() {
                Ok(config) => self.send(Command::Start(config)),
                Err(error) => self.form_error = Some(error),
            }
        }
    }

    fn dirty(&self) -> bool {
        self.repair_file || self.draft != self.saved
    }

    fn send(&mut self, command: Command) {
        if self.commands.send(command).is_ok() {
            self.pending = true;
            self.warning = None;
            self.foreground_restricted = false;
        } else {
            self.unavailable("Le service de détection est arrêté. Relancez l’utilitaire.");
        }
    }

    fn unavailable(&mut self, error: impl Into<String>) {
        self.listener = ListenerState::Unavailable;
        self.pending = false;
        self.foreground_restricted = false;
        let error = error.into();
        if self.close_all_pending {
            self.close_all_pending = false;
            self.close_error = Some(error.clone());
        }
        self.warning = Some(error);
    }

    fn receive(&mut self, ctx: &egui::Context) {
        loop {
            match self.updates.try_recv() {
                Ok(Update::Windows(windows)) => {
                    if !self.scanned {
                        self.warning = None;
                    }
                    self.scanned = true;
                    self.windows = windows;
                }
                Ok(Update::Running(running)) => {
                    if self.listener.is_available() {
                        self.listener = if running {
                            ListenerState::Active
                        } else {
                            ListenerState::Paused
                        };
                    }
                    self.pending = false;
                    self.foreground_restricted = false;
                }
                Ok(Update::Warning(error)) => {
                    self.foreground_restricted = false;
                    self.warning = Some(error);
                }
                #[cfg(windows)]
                Ok(Update::InvitationsNeedFocus(text)) => {
                    self.pending = false;
                    ctx.copy_text(text);
                    self.show_copied(ctx);
                    self.notification = Some("Invitations copiées");
                    self.warning = None;
                    self.foreground_restricted = true;
                }
                #[cfg(windows)]
                Ok(Update::ForegroundRestricted) => {
                    self.pending = false;
                    self.notification = None;
                    self.warning = None;
                    self.foreground_restricted = true;
                }
                Ok(Update::WindowsClosed(result)) => {
                    self.close_all_pending = false;
                    match result {
                        Ok(()) => {
                            self.close_confirmation_open = false;
                            self.close_error = None;
                            self.quitting = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(error) => self.close_error = Some(error),
                    }
                }
                Ok(Update::Invitations(result)) => {
                    self.pending = false;
                    self.foreground_restricted = false;
                    match result {
                        Ok(text) => {
                            ctx.copy_text(text);
                            self.show_copied(ctx);
                            self.notification = Some("Invitations copiées");
                        }
                        Err(error) => {
                            self.notification = None;
                            self.warning = Some(error);
                        }
                    }
                }
                #[cfg(target_os = "macos")]
                Ok(Update::AccessibilityBlocked(blocked)) => self.accessibility_blocked = blocked,
                Ok(Update::Failed(error)) => self.unavailable(error),
                Err(TryRecvError::Disconnected) if self.listener.is_available() => {
                    self.unavailable("Le service de détection est arrêté. Relancez l’utilitaire.");
                    break;
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
    }

    fn save(&mut self) {
        match save_settings(&self.path, &self.draft, self.first_run) {
            Ok(config) => {
                self.saved = self.draft.clone();
                self.repair_file = false;
                self.first_run = false;
                self.form_error = None;
                self.notification = Some("Configuration enregistrée");
                self.foreground_restricted = false;
                if self.listener.is_active() {
                    self.send(Command::Start(config));
                }
            }
            Err(error) => {
                self.notification = None;
                self.form_error = Some(error);
            }
        }
    }

    fn activate_shortcuts(&mut self) {
        let config = if self.first_run {
            match save_settings(&self.path, &self.saved, true) {
                Ok(config) => {
                    self.first_run = false;
                    Ok(config)
                }
                Err(error) => Err(error),
            }
        } else {
            self.saved.compile()
        };
        match config {
            Ok(config) => {
                self.form_error = None;
                self.send(Command::Start(config));
            }
            Err(error) => self.form_error = Some(error),
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(38.0, 38.0), egui::Sense::hover());
            ui.painter().rect_filled(mark, 10, INK);
            sigil(ui.painter(), mark.center(), 10.0, GOLD);
            ui.add_space(4.0);
            ui.label(RichText::new(APP_TITLE).strong().size(17.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (glyph, text) = if !self.listener.is_available() {
                    (ICON_ERROR, "Service arrêté")
                } else if self.pending {
                    (ICON_HOURGLASS, "Mise à jour…")
                } else if self.listener.is_active() {
                    (ICON_PAUSE, "Mettre en pause")
                } else {
                    (ICON_PLAY_ARROW, "Activer les raccourcis")
                };
                let button = if self.listener.is_active() {
                    icon_button(glyph, text)
                } else {
                    primary(glyph, text)
                };
                let response = ui.add_enabled(
                    self.listener.is_available()
                        && !self.pending
                        && (self.listener.is_active()
                            || (!self.accessibility_blocked && !self.dirty())),
                    button.min_size(vec2(150.0, 36.0)),
                );
                let clicked = response.clicked();
                if self.accessibility_blocked && !self.listener.is_active() {
                    response.on_disabled_hover_text(
                        "Autorisez l’accessibilité dans les Réglages Système.",
                    );
                } else if self.dirty() && !self.listener.is_active() {
                    response
                        .on_disabled_hover_text("Enregistrez les modifications avant d’activer.");
                }
                if clicked {
                    if self.listener.is_active() {
                        self.send(Command::Stop);
                    } else {
                        self.activate_shortcuts();
                    }
                }
                let (state, color) = if self.listener.is_active() {
                    ("ACTIVE", GREEN)
                } else {
                    ("EN PAUSE", MUTED)
                };
                ui.add_space(5.0);
                ui.label(RichText::new(state).strong().color(color).size(11.0));
                let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.0, color);
            });
        });
    }

    fn clients(&mut self, ui: &mut Ui) {
        panel().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(icon(ICON_DASHBOARD, GOLD));
                eyebrow(ui, "01  /  GROUPE", GOLD);
            });
            title(ui, "Fenêtres Dofus", 24.0, TEXT);
            ui.add_space(8.0);
            self.leader_panel(ui);
            ui.add_space(10.0);
            let count = self.windows.len();
            let summary = if self.accessibility_blocked {
                "Détection indisponible".into()
            } else if self.scanned {
                format!("{count} fenêtre{} détectée{}", plural(count), plural(count))
            } else if self.warning.is_some() {
                "Détection indisponible".into()
            } else {
                "Détection en cours…".into()
            };
            ui.label(RichText::new(summary).color(MUTED));
            ui.add_space(12.0);
            if self.windows.is_empty() {
                Frame::new()
                    .fill(CARD)
                    .corner_radius(10)
                    .inner_margin(12)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(RichText::new("Aucun client listé").strong());
                        if self.scanned {
                            ui.label(
                                RichText::new(
                                    "Ouvrez Dofus pour faire apparaître une fenêtre ici.",
                                )
                                .color(MUTED),
                            );
                        }
                    });
            }
            self.client_cards(ui);
            ui.add_space(10.0);
            ui.label(
                RichText::new(
                    "Glissez une fenêtre pour changer son numéro. Il reste le même tant qu’elle est ouverte.",
                )
                    .size(12.0)
                    .color(MUTED),
            );
        });
    }

    fn leader_panel(&mut self, ui: &mut Ui) {
        Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.5_f32, GOLD))
        .corner_radius(12)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(icon(ICON_GROUP, GOLD));
                eyebrow(ui, "CHEF DU GROUPE", GOLD);
            });
            ui.add_space(4.0);
            let selected = if self.draft.leader.is_empty() {
                "Première fenêtre disponible".to_owned()
            } else {
                self.draft.leader.clone()
            };
            ui.scope(|ui| {
                let style = ui.style_mut();
                style.spacing.button_padding = vec2(10.0, 9.0);
                style.visuals.widgets.inactive.bg_fill = BG;
                style.visuals.widgets.inactive.weak_bg_fill = BG;
                style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, GOLD);
                style.visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
                style.visuals.widgets.hovered.bg_fill = LINE;
                style.visuals.widgets.hovered.weak_bg_fill = LINE;
                style.visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
                style.visuals.widgets.active.corner_radius = CornerRadius::same(8);
                egui::ComboBox::from_id_salt("group_leader")
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(RichText::new(&selected).color(TEXT).strong())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.draft.leader,
                            String::new(),
                            "Première fenêtre disponible",
                        );
                        for (_, title) in &self.windows {
                            let name = account_name(title);
                            ui.selectable_value(&mut self.draft.leader, name.to_owned(), name);
                        }
                        if !self.draft.leader.is_empty()
                            && !self.windows.iter().any(|(_, title)| account_name(title) == self.draft.leader)
                        {
                            ui.label("Chef absent : la première fenêtre sera utilisée.");
                        }
                    })
                    .response
                    .on_hover_text(selected);
            });
            ui.add_space(6.0);
            let response = ui.add_enabled(
                self.listener.is_available()
                    && !self.pending
                    && !self.dirty()
                    && self.form_error.is_none()
                    && !self.accessibility_blocked
                    && self.windows.len() >= 2,
                primary(ICON_GROUP_ADD, "Copier les invitations")
                    .min_size(vec2(ui.available_width(), 42.0))
                    .wrap(),
            );
            if response.clicked() {
                self.notification = None;
                match self.saved.compile() {
                    Ok(config) => self.send(Command::PrepareInvitations(config)),
                    Err(error) => self.form_error = Some(error),
                }
            }
            response.on_hover_text(
                "Copie les /invite pour les personnages ouverts, sauf le chef, et active sa fenêtre. Collez ensuite dans son tchat.",
            ).on_disabled_hover_text(
                "Enregistrez le choix du chef et ouvrez au moins deux fenêtres Dofus.",
            );
        });
    }

    /// Cartes des fenêtres détectées, réordonnables par glisser-déposer.
    fn client_cards(&mut self, ui: &mut Ui) {
        let mut dropped = None;
        for (index, (slot, window_title)) in self.windows.iter().enumerate() {
            let card = ui.dnd_drag_source(ui.scope_id().with(("fenetre", slot)), index, |ui| {
                self.client_card(ui, *slot, window_title);
            });
            let response = card.response;
            if let Some(from) = response.dnd_hover_payload::<usize>() {
                let pointer = ui.input(|input| input.pointer.interact_pos());
                let below = pointer.is_some_and(|pos| pos.y > response.rect.center().y);
                if *from != index {
                    let y = if below {
                        response.rect.bottom() + 2.0
                    } else {
                        response.rect.top() - 2.0
                    };
                    ui.painter()
                        .hline(response.rect.x_range(), y, Stroke::new(2.0_f32, GOLD));
                }
                if response.dnd_release_payload::<usize>().is_some() {
                    dropped = Some((*from, index + usize::from(below)));
                }
            }
        }
        if let Some((from, insert_at)) = dropped {
            self.reorder(from, insert_at);
        }
    }

    fn client_card(&self, ui: &mut Ui, slot: usize, window_title: &str) {
        let character = character_from_title(window_title);
        let portrait = character
            .as_ref()
            .and_then(|character| self.portraits.for_class(character.class));
        Frame::new()
            .fill(CARD)
            .corner_radius(10)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (badge, _) = ui.allocate_exact_size(vec2(40.0, 40.0), egui::Sense::hover());
                    ui.painter().rect_filled(badge, 8, BG);
                    if let Some(portrait) = portrait {
                        let source_size = portrait.resolution_vec2();
                        let scale = (badge.width() / source_size.x)
                            .min(badge.height() / source_size.y)
                            .min(1.0);
                        let image_size = source_size * scale;
                        let image_rect = Rect::from_center_size(badge.center(), image_size);
                        egui::Image::new((portrait.id(), image_size))
                            .corner_radius(8)
                            .paint_at(ui, image_rect);
                        let chip = badge.right_bottom() - vec2(1.0, 1.0);
                        ui.painter()
                            .circle(chip, 7.5, BG, Stroke::new(1.0_f32, LINE));
                        ui.painter().text(
                            chip,
                            Align2::CENTER_CENTER,
                            slot,
                            FontId::monospace(9.0),
                            MUTED,
                        );
                    } else {
                        ui.painter().text(
                            badge.center(),
                            Align2::CENTER_CENTER,
                            slot,
                            FontId::monospace(12.0),
                            MUTED,
                        );
                    }
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        if let Some(character) = character {
                            ui.label(RichText::new(character.name).strong());
                            ui.label(RichText::new(character.class).color(GREEN).size(12.0));
                        } else {
                            ui.label(RichText::new(window_title).strong());
                            ui.label(RichText::new("Classe non détectée").color(MUTED).size(12.0));
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(icon(ICON_DRAG_INDICATOR, MUTED));
                    });
                });
            });
    }

    fn reorder(&mut self, from: usize, insert_at: usize) {
        if !move_item(&mut self.windows, from, insert_at) {
            return;
        }
        let order = self.windows.iter().map(|(slot, _)| *slot).collect();
        for (index, (slot, _)) in self.windows.iter_mut().enumerate() {
            *slot = index + 1;
        }
        if self.commands.send(Command::Reorder(order)).is_err() {
            self.unavailable("Le service de détection est arrêté. Relancez l’utilitaire.");
        }
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        panel().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(icon(ICON_SETTINGS, GOLD));
                eyebrow(ui, "02  /  CONFIGURATION", GOLD);
            });
            title(ui, "Raccourcis", 24.0, TEXT);
            ui.label(
                RichText::new("Cliquez sur une case, puis effectuez le raccourci à enregistrer.")
                    .color(MUTED),
            );
            ui.add_space(10.0);
            let width = (ui.available_width() - 150.0).clamp(90.0, 300.0);
            let slot_count = 8
                .max(self.draft.bindings.slots.len())
                .max(self.draft.keyboard.slots.len())
                .max(self.draft.mouse.slots.len())
                .max(self.windows.last().map_or(0, |(slot, _)| *slot));
            egui::Grid::new("shortcuts")
                .spacing([12.0, 7.0])
                .show(ui, |ui| {
                    eyebrow(ui, "ACTION", MUTED);
                    let shortcut_label = eyebrow(ui, "RACCOURCI", GREEN).id;
                    ui.end_row();
                    for (action, label) in
                        [
                            (Action::Next, "Suivante".into()),
                            (Action::Previous, "Précédente".into()),
                            (Action::Leader, "Chef du groupe".into()),
                        ]
                        .into_iter()
                        .chain((0..slot_count).map(|index| {
                            (Action::Slot(index), format!("Fenêtre {:02}", index + 1))
                        }))
                    {
                        let label = ui.label(label).id;
                        ui.vertical(|ui| {
                            let devices: Vec<_> = [Device::Any, Device::Keyboard, Device::Mouse]
                                .into_iter()
                                .filter(|&device| {
                                    !Target { device, action }.value(&self.draft).is_empty()
                                })
                                .collect();
                            let devices = if devices.is_empty() {
                                vec![Device::Any]
                            } else {
                                devices
                            };
                            for device in devices {
                                let target = Target { device, action };
                                let value = target.value(&self.draft);
                                let value = value.split_once('@').map_or(value, |(label, _)| label);
                                let text = if value.is_empty() {
                                    "Non assigné"
                                } else {
                                    value
                                };
                                let button = Button::new(RichText::new(text).monospace())
                                    .min_size(vec2(width, 28.0))
                                    .truncate();
                                if ui
                                    .add_enabled(!self.pending, button)
                                    .labelled_by(label)
                                    .labelled_by(shortcut_label)
                                    .clicked()
                                {
                                    self.capture = Some(Capture {
                                        target,
                                        resume: self.listener.is_active(),
                                        error: None,
                                        #[cfg(windows)]
                                        keys: crate::platform::keyboard_state(),
                                    });
                                    if self.listener.is_active() {
                                        self.send(Command::Stop);
                                    }
                                    ui.ctx().request_repaint();
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
            if cfg!(target_os = "macos") {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Sur Mac : Alt = Option, Cmd = Commande.")
                        .size(12.0)
                        .color(MUTED),
                );
            }
        });
    }

    fn capture_shortcut(&mut self, ctx: &egui::Context) {
        let Some(capture) = self.capture.as_mut() else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::unique("shortcut_capture")).show(ctx, |ui| {
            ui.set_min_width(320.0);
            ui.heading(capture.target.label());
            ui.label(if self.pending {
                "Mise en pause de la bascule…"
            } else {
                "Appuyez sur une touche, un bouton de souris ou utilisez la molette."
            });
            if let Some(error) = capture.error {
                ui.colored_label(RED, error);
            }
            ui.horizontal(|ui| {
                let cancel = ui.add_enabled(!self.pending, Button::new("Annuler"));
                let clear = ui.add_enabled(!self.pending, Button::new("Effacer le raccourci"));
                (cancel.clicked(), clear.clicked(), cancel.rect, clear.rect)
            })
            .inner
        });
        if self.pending {
            #[cfg(windows)]
            {
                capture.keys = crate::platform::keyboard_state();
            }
            return;
        }
        let result = if modal.inner.0 {
            None
        } else if modal.inner.1 {
            Some(String::new())
        } else {
            #[cfg(windows)]
            let windows_key = crate::platform::windows_key_down();
            #[cfg(not(windows))]
            let windows_key = false;
            let result = ctx.input(|input| {
                let events: Vec<_> = input.events.iter().filter(|event| {
                    !matches!(event, egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, .. }
                        if modal.inner.2.contains(*pos) || modal.inner.3.contains(*pos))
                }).cloned().collect();
                read_input(&events, Device::Any, windows_key)
            });
            #[cfg(windows)]
            let result = result.or_else(|| {
                if ctx.input(|input| input.focused) {
                    crate::platform::capture_keyboard(&mut capture.keys)
                        .map(|text| crate::shortcuts::parse_shortcut(&text).map(|_| text))
                } else {
                    capture.keys = crate::platform::keyboard_state();
                    None
                }
            });
            match result {
                Some(Ok(text)) => Some(text),
                Some(Err(error)) => {
                    capture.error = Some(error);
                    ctx.request_repaint();
                    return;
                }
                None => return,
            }
        };
        if let Some(text) = result {
            capture.target.set(&mut self.draft, text);
            if !self.repair_file {
                self.form_error = None;
            }
        }
        if capture.resume && self.listener.is_available() {
            match self.saved.compile() {
                Ok(config) => self.send(Command::Start(config)),
                Err(error) => self.form_error = Some(error),
            }
        }
        self.capture = None;
        ctx.request_repaint();
    }

    fn footer(&mut self, ui: &mut Ui) {
        const ROW_HEIGHT: f32 = 36.0;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), ROW_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
            let (text, color) = if self.dirty() {
                ("Modifications non enregistrées", GOLD)
            } else if self.foreground_restricted {
                if self.notification == Some("Invitations copiées") {
                    ("Invitations copiées : activez le chef", MUTED)
                } else {
                    ("Bascule manuelle requise", MUTED)
                }
            } else if let Some(text) = self.notification {
                (text, GREEN)
            } else {
                (concat!("Version ", env!("CARGO_PKG_VERSION")), MUTED)
            };
            ui.label(RichText::new(text).size(13.0).color(color))
                .on_hover_text(if self.foreground_restricted {
                    "Windows limite la bascule automatique. Si les invitations ont été copiées, sélectionnez la fenêtre du chef et collez-les dans son tchat.".into()
                } else {
                    self.path.display().to_string()
                });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        self.dirty() && !self.pending,
                        primary(ICON_SAVE, "Enregistrer").min_size(vec2(130.0, 36.0)),
                    )
                    .clicked()
                {
                    self.save();
                }
                if ui
                    .add_enabled(
                        self.dirty() && !self.pending && !self.repair_file,
                        icon_button(ICON_UNDO, "Annuler").min_size(vec2(92.0, 36.0)),
                    )
                    .clicked()
                {
                    self.draft = self.saved.clone();
                    self.form_error = None;
                }
            });
            },
        );
    }
}

impl Drop for Interface {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Quit);
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            eprintln!("Le service de détection s’est arrêté de manière inattendue.");
        }
    }
}

impl eframe::App for Interface {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        {
            while let Some(action) = self.tray.as_ref().and_then(tray::Tray::next_action) {
                tray::handle_window(
                    ctx,
                    &mut self.quitting,
                    &mut self.close_confirmation_open,
                    Some(action),
                );
            }
            tray::handle_window(
                ctx,
                &mut self.quitting,
                &mut self.close_confirmation_open,
                None,
            );
            if self.close_all_pending {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        self.receive(ctx);
        self.receive_software_update();
        if self.listener.is_available() {
            ctx.request_repaint_after(Duration::from_millis(if self.capture.is_some() {
                10
            } else {
                150
            }));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.render_ui(ui);
    }
}

impl Interface {
    fn render_ui(&mut self, ui: &mut Ui) {
        self.capture_shortcut(ui.ctx());
        let ctx = ui.ctx().clone();
        self.copied_snackbar(&ctx);
        egui::Panel::top("header")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(22, 12)),
            )
            .show(ui, |ui| self.header(ui));
        egui::Panel::bottom("footer")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(22, 10)),
            )
            .show(ui, |ui| self.footer(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::new()
                            .inner_margin(Margin::same(16)) // = GAP
                            .show(ui, |ui| {
                                let top = ui.cursor().min.y;
                                let gap = GAP - ui.spacing().item_spacing.y;
                                let separate = |ui: &mut Ui| {
                                    if ui.cursor().min.y > top {
                                        ui.add_space(gap);
                                    }
                                };
                                self.software_update_banner(ui);
                                #[cfg(target_os = "macos")]
                                if self.accessibility_blocked {
                                    separate(ui);
                                    if accessibility_warning(ui) {
                                        self.warning =
                                            crate::platform::open_accessibility_settings().err();
                                    }
                                }
                                for message in
                                    [&self.warning, &self.form_error].into_iter().flatten()
                                {
                                    separate(ui);
                                    warning_frame().show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal(|ui| warning_text(ui, message));
                                    });
                                }
                                separate(ui);
                                let width = ui.available_width();
                                let left = (width * 0.3).max(204.0);
                                ui.horizontal_top(|ui| {
                                    ui.allocate_ui_with_layout(
                                        vec2(left, 0.0),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            ui.set_width(left);
                                            self.clients(ui);
                                        },
                                    );
                                    ui.add_space(GAP - ui.spacing().item_spacing.x);
                                    let right = width - left - GAP;
                                    ui.allocate_ui_with_layout(
                                        vec2(right, 0.0),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            ui.set_width(right);
                                            self.shortcuts(ui);
                                        },
                                    );
                                });
                            });
                    });
            });
        self.close_confirmation(&ctx);
    }

    fn close_confirmation(&mut self, ctx: &egui::Context) {
        if !self.close_confirmation_open {
            return;
        }
        let enabled = !self.close_all_pending;
        let modal = egui::Modal::new(egui::Id::unique("close_confirmation"))
            .backdrop_color(Color::from_black_alpha(185))
            .frame(close_confirmation_frame())
            .show(ctx, |ui| {
                ui.set_width(468.0);
                eyebrow(ui, "GESTIONNAIRE DE FENÊTRES", GREEN);
                ui.add_space(5.0);
                title(ui, "À bientôt ?", 26.0, TEXT);
                ui.add_space(3.0);
                ui.label(
                    RichText::new("Choisissez ce que vous souhaitez faire avant de partir.")
                        .size(13.0)
                        .color(MUTED),
                );
                ui.add_space(14.0);
                if let Some(error) = &self.close_error {
                    warning_frame().show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| warning_text(ui, error));
                    });
                    ui.add_space(8.0);
                }
                if self.close_all_pending {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Fermeture des fenêtres Dofus…").color(MUTED));
                    });
                    ui.add_space(8.0);
                }
                let (reduce, close_all, quit) = ui
                    .add_enabled_ui(enabled, |ui| {
                        let reduce = close_option(
                            ui,
                            ICON_MINIMIZE,
                            tray::REDUCE_LABEL,
                            "Le gestionnaire reste actif en arrière-plan.",
                            GREEN,
                        );
                        ui.add_space(3.0);
                        let quit = close_option(
                            ui,
                            ICON_LOGOUT,
                            "Juste quitter le gestionnaire",
                            "Vos fenêtres Dofus restent ouvertes.",
                            GOLD,
                        );
                        ui.add_space(3.0);
                        let close_all = close_option(
                            ui,
                            ICON_WINDOW_CLOSED,
                            "Fermer toutes les fenêtres et fermer le gestionnaire",
                            "Une confirmation peut être demandée dans Dofus.",
                            RED,
                        );
                        (reduce, close_all, quit)
                    })
                    .inner;
                ui.add_space(8.0);
                let cancel = ui
                    .add_enabled(enabled, Button::new("Annuler").frame(false))
                    .clicked();
                (reduce, close_all, quit, cancel)
            });
        if !self.close_all_pending && (modal.inner.3 || modal.should_close()) {
            self.close_confirmation_open = false;
            self.close_error = None;
            return;
        }
        if modal.inner.0 {
            self.close_confirmation_open = false;
            self.close_error = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        } else if modal.inner.1 {
            self.close_error = None;
            if self.commands.send(Command::CloseAllWindows).is_ok() {
                self.close_all_pending = true;
            } else {
                self.close_error =
                    Some("Le service de détection est arrêté. Relancez l’utilitaire.".into());
            }
        } else if modal.inner.2 {
            self.close_confirmation_open = false;
            self.close_error = None;
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    #[cfg(test)]
    fn render(&mut self, ctx: &egui::Context) {
        ctx.root_ui(|ui| self.render_ui(ui));
    }
}

fn close_confirmation_frame() -> Frame {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(18)
        .inner_margin(24)
        .shadow(egui::Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: Color::from_black_alpha(120),
        })
}

fn close_option(
    ui: &mut Ui,
    glyph: egui_material_icons::MaterialIcon,
    label: &str,
    description: &str,
    accent: Color,
) -> bool {
    let mut frame = Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(11)
        .inner_margin(Margin::symmetric(12, 10))
        .begin(ui);
    frame
        .content_ui
        .set_width((ui.available_width() - 26.0).max(0.0));
    let row_width = frame.content_ui.available_width();
    frame.content_ui.allocate_ui_with_layout(
        vec2(row_width, 40.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.allocate_ui_with_layout(
                vec2(40.0, 40.0),
                Layout::top_down(Align::Center).with_main_align(Align::Center),
                |ui| {
                    Frame::new()
                        .fill(accent.gamma_multiply(0.12))
                        .corner_radius(8)
                        .inner_margin(8)
                        .show(ui, |ui| {
                            ui.label(icon(glyph, accent).size(20.0));
                        });
                },
            );
            let text_width = (ui.available_width() - 28.0).max(0.0);
            ui.allocate_ui_with_layout(
                vec2(text_width, 40.0),
                Layout::top_down(Align::Min).with_main_align(Align::Center),
                |ui| {
                    ui.label(RichText::new(label).size(14.0).color(TEXT).strong());
                    ui.label(RichText::new(description).size(12.0).color(MUTED));
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(icon(ICON_KEYBOARD_ARROW_RIGHT, MUTED).size(20.0));
            });
        },
    );
    let response = frame
        .allocate_space(ui)
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    if (response.hovered() || response.has_focus()) && ui.is_enabled() {
        frame.frame.fill = Color::from_rgb(46, 67, 53);
        frame.frame.stroke = Stroke::new(1.0, accent);
    }
    frame.paint(ui);
    response.clicked()
}

fn warning_frame() -> Frame {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, RED))
        .inner_margin(12)
        .corner_radius(10)
}

fn warning_text(ui: &mut Ui, message: &str) {
    ui.label(icon(ICON_WARNING, RED));
    ui.add(egui::Label::new(RichText::new(message).color(RED)).wrap());
}

#[cfg(target_os = "macos")]
fn accessibility_warning(ui: &mut Ui) -> bool {
    const BUTTON_HEIGHT: f32 = 36.0;
    warning_frame()
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let clicked = ui
                    .add(
                        icon_button(ICON_SETTINGS, "Ouvrir Accessibilité")
                            .min_size(vec2(164.0, BUTTON_HEIGHT)),
                    )
                    .clicked();
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), BUTTON_HEIGHT),
                    Layout::left_to_right(Align::Center),
                    |ui| warning_text(ui, crate::platform::AX_PERMISSION),
                );
                clicked
            })
            .inner
        })
        .inner
}

fn save_settings(path: &Path, settings: &Settings, new_file: bool) -> Result<Config, String> {
    let config = settings.compile()?;
    let content = toml::to_string_pretty(settings).map_err(|error| error.to_string())?;
    let write = || -> std::io::Result<()> {
        let parent = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(content.as_bytes())?;
        file.as_file().sync_all()?;
        if new_file {
            file.persist_noclobber(path)?;
        } else {
            file.persist(path)?;
        }
        Ok(())
    };
    write().map_err(|error| format!("Impossible d’enregistrer {} : {error}", path.display()))?;
    Ok(config)
}

fn panel() -> Frame {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(14)
        .inner_margin(16)
}

/// Déplace l’élément `from` juste avant la position `insert_at` (comptée avant le retrait).
fn move_item<T>(items: &mut Vec<T>, from: usize, insert_at: usize) -> bool {
    if from >= items.len() || insert_at > items.len() || insert_at == from || insert_at == from + 1
    {
        return false;
    }
    let item = items.remove(from);
    items.insert(
        if insert_at > from {
            insert_at - 1
        } else {
            insert_at
        },
        item,
    );
    true
}

fn icon(glyph: egui_material_icons::MaterialIcon, color: Color) -> RichText {
    egui_material_icons::icon_text(glyph)
        .size(16.0)
        .color(color)
}

fn software_update_card(ui: &mut Ui, update: &crate::updater::Available) -> bool {
    const BUTTON_HEIGHT: f32 = 36.0;
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, LINE))
        .inner_margin(12)
        .corner_radius(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let row =
                Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), BUTTON_HEIGHT));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(row)
                    .layout(Layout::right_to_left(Align::Center)),
                |ui| {
                    let clicked = ui
                        .add(
                            icon_button(ICON_SYSTEM_UPDATE_ALT, "Mettre à jour")
                                .min_size(vec2(140.0, BUTTON_HEIGHT)),
                        )
                        .on_hover_text(format!(
                            "Télécharger et installer la version {}",
                            update.version
                        ))
                        .clicked();
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), BUTTON_HEIGHT),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.label(icon(ICON_INFO, MUTED));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "Une nouvelle version de Dofunities ({}) est disponible.",
                                        update.version
                                    ))
                                    .color(TEXT),
                                )
                                .wrap(),
                            );
                        },
                    );
                    clicked
                },
            )
            .inner
        })
        .inner
}

fn icon_button(glyph: egui_material_icons::MaterialIcon, text: &str) -> Button<'static> {
    Button::new((icon(glyph, MUTED), RichText::new(text)))
}

fn primary(glyph: egui_material_icons::MaterialIcon, text: &str) -> Button<'static> {
    Button::new((icon(glyph, INK), RichText::new(text).color(INK).strong()))
        .fill(GOLD)
        .corner_radius(8)
}

fn eyebrow(ui: &mut Ui, text: &str, color: Color) -> egui::Response {
    ui.label(
        RichText::new(text)
            .size(11.0)
            .color(color)
            .strong()
            .extra_letter_spacing(1.1),
    )
}

fn title(ui: &mut Ui, text: &str, size: f32, color: Color) {
    ui.label(
        RichText::new(text)
            .font(FontId::new(size, FontFamily::Name("heading".into())))
            .color(color),
    );
}

fn sigil(painter: &Painter, center: Pos2, radius: f32, color: Color) {
    painter.add(Shape::convex_polygon(
        vec![
            center + vec2(0.0, -radius),
            center + vec2(radius * 0.63, 0.0),
            center + vec2(0.0, radius),
            center + vec2(-radius * 0.63, 0.0),
        ],
        color.gamma_multiply(0.19),
        Stroke::new(1.3_f32, color),
    ));
    if radius >= 10.0 {
        painter.circle_filled(center, radius * 0.22, color);
    }
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn set_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut fonts = egui::FontDefinitions::default();
    let font = |bytes: &'static [u8], weight: f32| {
        let mut data = FontData::from_static(bytes);
        data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", weight)]);
        std::sync::Arc::new(data)
    };
    fonts.font_data.insert(
        "inter".into(),
        font(include_bytes!("../assets/fonts/Inter.ttf"), 400.0),
    );
    fonts.font_data.insert(
        "manrope".into(),
        font(include_bytes!("../assets/fonts/Manrope.ttf"), 700.0),
    );
    let mut body = fonts.families[&FontFamily::Proportional].clone();
    let mut headings = body.clone();
    body.insert(0, "inter".into());
    headings.insert(0, "manrope".into());
    fonts.families.insert(FontFamily::Proportional, body);
    fonts
        .families
        .insert(FontFamily::Name("heading".into()), headings);
    ctx.set_fonts(fonts);
    egui_material_icons::initialize(ctx);
    ctx.global_style_mut(|style| {
        style.spacing.item_spacing = Vec2::new(12.0, 6.0);
        style.visuals = egui::Visuals::dark();
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.extreme_bg_color = BG;
        style.visuals.widgets.inactive.bg_fill = CARD;
        style.visuals.widgets.inactive.weak_bg_fill = CARD;
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, GREEN);
        style.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, GOLD);
        style.visuals.selection.bg_fill = LINE;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_persists_both_devices_and_rejects_bad_edits_without_overwriting() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config/shortcuts.toml");
        let mut settings = Settings::parse(DEFAULT_SETTINGS).unwrap();
        settings.mouse.slots = vec![String::new(), "Alt+WheelUp".into()];
        save_settings(&path, &settings, false).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(Settings::parse(&saved).unwrap(), settings);

        settings.keyboard.next = "UnknownKey".into();
        assert!(save_settings(&path, &settings, false).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
    }

    #[test]
    fn moving_a_window_inserts_it_at_the_drop_position() {
        let mut items = vec![1, 2, 3, 4];
        assert!(move_item(&mut items, 0, 3));
        assert_eq!(items, [2, 3, 1, 4]);
        assert!(move_item(&mut items, 3, 0));
        assert_eq!(items, [4, 2, 3, 1]);
        assert!(!move_item(&mut items, 1, 1));
        assert!(!move_item(&mut items, 1, 2));
        assert!(!move_item(&mut items, 9, 0));
    }

    fn test_interface(ctx: &egui::Context) -> (Interface, Receiver<Command>) {
        let settings = Settings::parse(DEFAULT_SETTINGS).unwrap();
        let (commands, command_rx) = mpsc::channel();
        let (_, updates) = mpsc::channel();
        set_theme(ctx);
        let interface = Interface {
            path: "shortcuts.toml".into(),
            saved: settings.clone(),
            draft: settings,
            repair_file: false,
            first_run: false,
            form_error: None,
            notification: None,
            copied_until: None,
            foreground_restricted: false,
            warning: None,
            accessibility_blocked: false,
            commands,
            updates,
            worker: None,
            listener: ListenerState::Paused,
            pending: false,
            scanned: true,
            windows: vec![(1, "Exemple-Doku - Sadida - 3.8.4.9 - Release".into())],
            portraits: ClassPortraits::load(ctx),
            capture: None,
            software_update: SoftwareUpdate::Current,
            software_update_rx: None,
            tray: None,
            quitting: false,
            close_confirmation_open: false,
            close_all_pending: false,
            close_error: None,
            #[cfg(windows)]
            instance_guard: None,
        };
        (interface, command_rx)
    }

    struct TestOutput(Option<egui::FullOutput>);

    impl TestOutput {
        fn new(output: egui::FullOutput) -> Self {
            Self(Some(output))
        }
    }

    impl std::ops::Deref for TestOutput {
        type Target = egui::FullOutput;

        fn deref(&self) -> &Self::Target {
            self.0.as_ref().expect("test output is present")
        }
    }

    impl Drop for TestOutput {
        fn drop(&mut self) {
            if let Some(output) = self.0.take() {
                output.drop_without_applying_deltas();
            }
        }
    }

    fn run_frame(
        ctx: &egui::Context,
        input: egui::RawInput,
        run: impl FnMut(&egui::Context),
    ) -> TestOutput {
        TestOutput::new(ctx.run_pass(input, run))
    }

    fn bounds(output: &egui::FullOutput, label: &str) -> Option<Rect> {
        output.shapes.iter().find_map(|entry| match &entry.shape {
            Shape::Text(text) if text.galley.text() == label => Some(text.visual_bounding_rect()),
            _ => None,
        })
    }

    fn text_layout_bounds(output: &egui::FullOutput, label: &str) -> Option<Rect> {
        output.shapes.iter().find_map(|entry| match &entry.shape {
            Shape::Text(text) if text.galley.text() == label => {
                Some(text.galley.rect.translate(text.pos.to_vec2()))
            }
            _ => None,
        })
    }

    fn click_close_option(ui: &mut Interface, ctx: &egui::Context, label: &str) -> TestOutput {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(760.0, 540.0));
        let frame = |ui: &mut Interface, events| {
            run_frame(
                ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| ui.close_confirmation(ctx),
            )
        };
        drop(frame(ui, vec![]));
        let shown = frame(ui, vec![]);
        let pos = bounds(&shown, label)
            .unwrap_or_else(|| panic!("bouton de fermeture absent : {label}"))
            .center();
        drop(shown);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        drop(frame(
            ui,
            vec![egui::Event::PointerMoved(pos), button(true)],
        ));
        frame(ui, vec![button(false)])
    }

    #[test]
    fn update_card_appears_only_when_an_update_is_available() {
        let ctx = egui::Context::default();
        let (mut ui, _) = test_interface(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(760.0, 540.0));
        let frame = |ui: &mut Interface| {
            run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| ui.render(ctx),
            )
        };

        assert!(bounds(&frame(&mut ui), ICON_SYSTEM_UPDATE_ALT.codepoint).is_none());
        ui.software_update = SoftwareUpdate::Checking;
        assert!(bounds(&frame(&mut ui), ICON_SYSTEM_UPDATE_ALT.codepoint).is_none());

        let (tx, rx) = mpsc::channel();
        ui.software_update_rx = Some(rx);
        tx.send(UpdateResult::Checked(Err("Dépôt inaccessible".into())))
            .unwrap();
        ui.receive_software_update();
        assert!(matches!(ui.software_update, SoftwareUpdate::Unavailable));
        let output = frame(&mut ui);
        assert!(bounds(&output, ICON_SYSTEM_UPDATE_ALT.codepoint).is_none());
        assert!(bounds(&output, "Mise à jour : Dépôt inaccessible").is_none());

        ui.software_update = SoftwareUpdate::Available(crate::updater::Available::for_test());
        let output = frame(&mut ui);
        let message = bounds(
            &output,
            "Une nouvelle version de Dofunities (1.2.3) est disponible.",
        )
        .expect("message de mise à jour");
        let button = bounds(&output, "Mettre à jour").expect("bouton de mise à jour");
        let cards = bounds(&output, "01  /  GROUPE").expect("carte des fenêtres");
        assert!(screen.contains_rect(button));
        assert!(message.top() > 65.0);
        assert!(button.left() > message.right());
        assert!(button.bottom() < cards.top());

        ui.software_update = SoftwareUpdate::Installing;
        let (tx, rx) = mpsc::channel();
        ui.software_update_rx = Some(rx);
        tx.send(UpdateResult::Installed(Err(
            "Échec du téléchargement".into()
        )))
        .unwrap();
        ui.receive_software_update();
        assert!(matches!(ui.software_update, SoftwareUpdate::Failed(_)));
        let output = frame(&mut ui);
        assert!(bounds(&output, ICON_SYSTEM_UPDATE_ALT.codepoint).is_none());
        assert!(bounds(&output, "Mise à jour : Échec du téléchargement").is_some());
    }

    #[test]
    fn footer_version_is_vertically_centered_with_buttons() {
        let ctx = egui::Context::default();
        let (mut ui, _) = test_interface(&ctx);
        let output = run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760.0, 540.0))),
                ..Default::default()
            },
            |ctx| ui.render(ctx),
        );
        let version = bounds(&output, concat!("Version ", env!("CARGO_PKG_VERSION")))
            .expect("numéro de version");
        let save = bounds(&output, "Enregistrer").expect("bouton Enregistrer");
        assert!((version.center().y - save.center().y).abs() < 2.0);
    }

    #[test]
    fn update_card_button_installs_the_update() {
        let ctx = egui::Context::default();
        set_theme(&ctx);
        let update = crate::updater::Available::for_test();
        let frame = |events| {
            let mut clicked = false;
            let output = run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760.0, 540.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            clicked = software_update_card(ui, &update);
                        });
                    });
                },
            );
            (output, clicked)
        };
        let (output, _) = frame(vec![]);
        let pos = bounds(&output, "Mettre à jour")
            .expect("bouton de mise à jour")
            .center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), button(true)]);
        let (_, clicked) = frame(vec![button(false)]);
        assert!(clicked);
    }

    #[test]
    fn startup_activates_saved_bindings_only_when_configuration_is_valid() {
        let ctx = egui::Context::default();
        let (mut ui, commands) = test_interface(&ctx);
        ui.start_on_launch();
        match commands.try_recv() {
            Ok(Command::Start(config)) => {
                assert_eq!(config.bindings, ui.saved.compile().unwrap().bindings);
            }
            _ => panic!("les raccourcis enregistrés n'ont pas été activés"),
        }
        assert!(ui.pending);

        let (mut ui, commands) = test_interface(&ctx);
        ui.form_error = Some("configuration invalide".into());
        ui.start_on_launch();
        assert!(commands.try_recv().is_err());
        assert!(!ui.pending);
    }

    #[test]
    fn first_launch_stays_paused_until_explicit_activation() {
        let ctx = egui::Context::default();
        let directory = tempfile::tempdir().unwrap();
        let (mut ui, commands) = test_interface(&ctx);
        ui.path = directory.path().join("shortcuts.toml");
        ui.first_run = true;

        ui.start_on_launch();
        assert!(commands.try_recv().is_err());
        assert!(!ui.path.exists());
        assert!(!ui.listener.is_active());

        ui.activate_shortcuts();
        assert!(matches!(commands.try_recv(), Ok(Command::Start(_))));
        assert!(ui.path.exists());
        assert!(!ui.first_run);
        ui.pending = false;
        ui.start_on_launch();
        assert!(matches!(commands.try_recv(), Ok(Command::Start(_))));
    }

    #[test]
    fn first_activation_does_not_overwrite_a_new_configuration() {
        let ctx = egui::Context::default();
        let directory = tempfile::tempdir().unwrap();
        let (mut ui, commands) = test_interface(&ctx);
        ui.path = directory.path().join("shortcuts.toml");
        ui.first_run = true;
        std::fs::write(&ui.path, "configuration externe").unwrap();

        ui.activate_shortcuts();
        assert!(commands.try_recv().is_err());
        assert!(ui.form_error.is_some());
        assert_eq!(
            std::fs::read_to_string(&ui.path).unwrap(),
            "configuration externe"
        );
    }

    #[test]
    fn pause_button_stops_active_shortcuts() {
        let ctx = egui::Context::default();
        let (mut ui, commands) = test_interface(&ctx);
        let (updates, receiver) = mpsc::channel();
        ui.updates = receiver;
        ui.listener = ListenerState::Active;
        let frame = |ui: &mut Interface, events| {
            run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 770.0))),
                    events,
                    ..Default::default()
                },
                |ctx| ui.render(ctx),
            )
        };
        let output = frame(&mut ui, vec![]);
        let pos = bounds(&output, "Mettre en pause").unwrap().center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut ui, vec![egui::Event::PointerMoved(pos), button(true)]);
        frame(&mut ui, vec![button(false)]);
        assert!(matches!(commands.try_recv(), Ok(Command::Stop)));
        assert!(ui.pending);

        updates.send(Update::Running(false)).unwrap();
        ui.receive(&ctx);
        assert!(!ui.listener.is_active());
        assert!(!ui.pending);
        assert!(bounds(&frame(&mut ui, vec![]), "Activer les raccourcis").is_some());
    }

    #[test]
    fn remapped_mouse_button_is_captured_and_saved() {
        let ctx = egui::Context::default();
        let (mut ui, _) = test_interface(&ctx);
        ui.draft =
            Settings::parse("executables = ['Dofus.exe']\n[keyboard]\nprevious = 'Ctrl+Alt+Left'")
                .unwrap();
        let directory = tempfile::tempdir().unwrap();
        ui.path = directory.path().join("shortcuts.toml");
        ui.capture = Some(Capture {
            target: Target {
                device: Device::Mouse,
                action: Action::Next,
            },
            resume: false,
            error: None,
            #[cfg(windows)]
            keys: [false; 256],
        });
        let frame = |ui: &mut Interface, events| {
            let _ = run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 770.0))),
                    focused: false,
                    events,
                    ..Default::default()
                },
                |ctx| ui.render(ctx),
            );
        };
        frame(&mut ui, vec![]);
        frame(
            &mut ui,
            vec![egui::Event::Key {
                key: egui::Key::F15,
                physical_key: Some(egui::Key::F15),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(ui.capture.is_none());
        assert_eq!(ui.draft.mouse.next, "F15");
        save_settings(&ui.path, &ui.draft, false).unwrap();
        let saved = std::fs::read_to_string(&ui.path).unwrap();
        assert_eq!(Settings::parse(&saved).unwrap().mouse.next, "F15");
        assert!(
            Config::parse(&saved)
                .unwrap()
                .bindings
                .iter()
                .any(|(shortcut, action)| {
                    *action == Action::Next
                        && shortcut.input == crate::shortcuts::Input::Keyboard(0x7e)
                })
        );
    }

    #[test]
    fn invitations_are_copied_only_after_successful_preparation() {
        let ctx = egui::Context::default();
        let (mut ui, _) = test_interface(&ctx);
        let (updates, receiver) = mpsc::channel();
        ui.updates = receiver;
        ui.pending = true;
        updates
            .send(Update::Invitations(Ok(
                "/invite CharacterTwo; /invite CharacterThree".into(),
            )))
            .unwrap();
        let output = run_frame(&ctx, egui::RawInput::default(), |ctx| ui.receive(ctx));
        assert!(!ui.pending);
        assert!(output.platform_output.commands.iter().any(|command| matches!(
            command, egui::OutputCommand::CopyText(text) if text == "/invite CharacterTwo; /invite CharacterThree"
        )));
        drop(output);
        let at = |time| egui::RawInput {
            time: Some(time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760.0, 540.0))),
            ..Default::default()
        };
        let shown = run_frame(&ctx, at(1.0), |ctx| ui.render(ctx));
        assert!(bounds(&shown, PASTE_INSTRUCTION).is_some());
        drop(shown);
        let hidden = run_frame(&ctx, at(1.0 + COPIED_SNACKBAR_SECONDS + 0.1), |ctx| {
            ui.render(ctx);
        });
        assert!(bounds(&hidden, PASTE_INSTRUCTION).is_none());
        drop(hidden);

        ui.pending = true;
        updates
            .send(Update::Invitations(Err("Activation refusée".into())))
            .unwrap();
        let output = run_frame(&ctx, egui::RawInput::default(), |ctx| ui.receive(ctx));
        assert!(!ui.pending);
        assert_eq!(ui.warning.as_deref(), Some("Activation refusée"));
        assert!(ui.notification.is_none());
        assert!(
            !output
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::CopyText(_)))
        );
    }

    #[test]
    fn close_confirmation_offers_all_options_and_can_minimize_to_tray() {
        let ctx = egui::Context::default();
        let (mut ui, commands) = test_interface(&ctx);
        ui.close_confirmation_open = true;
        drop(run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760.0, 540.0))),
                ..Default::default()
            },
            |ctx| ui.close_confirmation(ctx),
        ));
        let output = run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760.0, 540.0))),
                ..Default::default()
            },
            |ctx| ui.close_confirmation(ctx),
        );
        for label in [
            tray::REDUCE_LABEL,
            "Fermer toutes les fenêtres et fermer le gestionnaire",
            "Juste quitter le gestionnaire",
            "Annuler",
        ] {
            let rect = bounds(&output, label).unwrap_or_else(|| panic!("option absente : {label}"));
            assert!(
                Rect::from_min_size(Pos2::ZERO, vec2(760.0, 540.0)).contains_rect(rect),
                "option hors écran : {label}"
            );
        }
        for (glyph, label, description) in [
            (
                ICON_MINIMIZE,
                tray::REDUCE_LABEL,
                "Le gestionnaire reste actif en arrière-plan.",
            ),
            (
                ICON_LOGOUT,
                "Juste quitter le gestionnaire",
                "Vos fenêtres Dofus restent ouvertes.",
            ),
            (
                ICON_WINDOW_CLOSED,
                "Fermer toutes les fenêtres et fermer le gestionnaire",
                "Une confirmation peut être demandée dans Dofus.",
            ),
        ] {
            let icon = text_layout_bounds(&output, glyph.codepoint).unwrap();
            let text = text_layout_bounds(&output, label)
                .unwrap()
                .union(text_layout_bounds(&output, description).unwrap());
            let card = output
                .shapes
                .iter()
                .find_map(|entry| match &entry.shape {
                    Shape::Rect(shape)
                        if shape.rect.width() > 400.0
                            && (50.0..90.0).contains(&shape.rect.height())
                            && shape.rect.contains(text.center()) =>
                    {
                        Some(shape.rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("carte absente pour {label}"));
            assert!(
                (icon.center().y - text.center().y).abs() < 3.0,
                "icône et texte non alignés : {label} ({icon:?}, {text:?})"
            );
            assert!(
                (card.center().y - text.center().y).abs() < 3.0,
                "contenu non centré : {label} ({card:?}, {text:?})"
            );
        }
        drop(output);

        let output = click_close_option(&mut ui, &ctx, tray::REDUCE_LABEL);
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Visible(false))
        );
        assert!(!ui.close_confirmation_open);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn close_confirmation_can_quit_only_the_manager() {
        let ctx = egui::Context::default();
        let (mut ui, commands) = test_interface(&ctx);
        ui.close_confirmation_open = true;

        let output = click_close_option(&mut ui, &ctx, "Juste quitter le gestionnaire");
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Close)
        );
        assert!(ui.quitting);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn close_confirmation_can_be_cancelled() {
        let ctx = egui::Context::default();
        let (mut ui, commands) = test_interface(&ctx);
        ui.close_confirmation_open = true;

        let _output = click_close_option(&mut ui, &ctx, "Annuler");
        assert!(!ui.close_confirmation_open);
        assert!(!ui.quitting);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn close_confirmation_disables_choices_while_closing_windows() {
        let ctx = egui::Context::default();
        let (mut ui, commands) = test_interface(&ctx);
        ui.close_confirmation_open = true;
        ui.close_all_pending = true;

        let _output = click_close_option(&mut ui, &ctx, "Juste quitter le gestionnaire");
        assert!(ui.close_confirmation_open);
        assert!(ui.close_all_pending);
        assert!(!ui.quitting);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn close_confirmation_waits_for_dofus_close_requests_before_quitting() {
        let ctx = egui::Context::default();
        let (mut ui, commands) = test_interface(&ctx);
        ui.close_confirmation_open = true;

        let output = click_close_option(
            &mut ui,
            &ctx,
            "Fermer toutes les fenêtres et fermer le gestionnaire",
        );
        assert!(matches!(commands.try_recv(), Ok(Command::CloseAllWindows)));
        assert!(ui.close_all_pending);
        assert!(
            !output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Close)
        );
        drop(output);

        let (updates, receiver) = mpsc::channel();
        ui.updates = receiver;
        updates.send(Update::WindowsClosed(Ok(()))).unwrap();
        let output = run_frame(&ctx, egui::RawInput::default(), |ctx| ui.receive(ctx));
        assert!(!ui.close_all_pending);
        assert!(ui.quitting);
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Close)
        );
    }

    #[test]
    fn close_confirmation_keeps_manager_open_when_closing_windows_fails() {
        let ctx = egui::Context::default();
        let (mut ui, _) = test_interface(&ctx);
        let (updates, receiver) = mpsc::channel();
        ui.updates = receiver;
        ui.close_confirmation_open = true;
        ui.close_all_pending = true;
        updates
            .send(Update::WindowsClosed(Err("Accès refusé".into())))
            .unwrap();

        let output = run_frame(&ctx, egui::RawInput::default(), |ctx| ui.receive(ctx));
        assert!(ui.close_confirmation_open);
        assert!(!ui.close_all_pending);
        assert!(!ui.quitting);
        assert_eq!(ui.close_error.as_deref(), Some("Accès refusé"));
        assert!(
            !output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::Close)
        );
    }

    #[cfg(windows)]
    #[test]
    fn foreground_restriction_is_information_not_an_error_or_clipboard_success() {
        let ctx = egui::Context::default();
        let (mut ui, _) = test_interface(&ctx);
        let (updates, receiver) = mpsc::channel();
        ui.updates = receiver;
        ui.pending = true;
        updates.send(Update::ForegroundRestricted).unwrap();
        let output = run_frame(&ctx, egui::RawInput::default(), |ctx| ui.receive(ctx));
        assert!(!ui.pending);
        assert!(ui.foreground_restricted);
        assert!(ui.warning.is_none());
        assert!(ui.notification.is_none());
        assert!(
            !output
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::CopyText(_)))
        );
        updates
            .send(Update::Warning("La fenêtre n’est plus disponible.".into()))
            .unwrap();
        let _ = run_frame(&ctx, egui::RawInput::default(), |ctx| ui.receive(ctx));
        assert!(!ui.foreground_restricted);
        assert_eq!(
            ui.warning.as_deref(),
            Some("La fenêtre n’est plus disponible.")
        );
    }

    #[cfg(windows)]
    #[test]
    fn invitations_are_copied_even_when_windows_blocks_foreground_activation() {
        let ctx = egui::Context::default();
        let (mut ui, _) = test_interface(&ctx);
        let (updates, receiver) = mpsc::channel();
        ui.updates = receiver;
        ui.pending = true;
        updates
            .send(Update::InvitationsNeedFocus(
                "/invite CharacterTwo; /invite CharacterThree".into(),
            ))
            .unwrap();
        let output = run_frame(&ctx, egui::RawInput::default(), |ctx| ui.receive(ctx));
        assert!(!ui.pending);
        assert!(ui.foreground_restricted);
        assert!(ui.warning.is_none());
        assert_eq!(ui.notification, Some("Invitations copiées"));
        assert!(output.platform_output.commands.iter().any(|command| matches!(
            command, egui::OutputCommand::CopyText(text) if text == "/invite CharacterTwo; /invite CharacterThree"
        )));
    }

    #[test]
    fn invitations_use_the_saved_leader_even_while_shortcuts_are_paused() {
        let ctx = egui::Context::default();
        let (mut ui, commands) = test_interface(&ctx);
        ui.saved.leader = "Chef".into();
        ui.draft = ui.saved.clone();
        ui.windows
            .push((2, "Chef - Crâ - 3.8.4.9 - Release".into()));
        let frame = |ui: &mut Interface, events| {
            run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 770.0))),
                    events,
                    ..Default::default()
                },
                |ctx| ui.render(ctx),
            )
        };
        let output = frame(&mut ui, vec![]);
        let pos = bounds(&output, "Copier les invitations").unwrap().center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut ui, vec![egui::Event::PointerMoved(pos), button(true)]);
        frame(&mut ui, vec![button(false)]);
        match commands.try_recv() {
            Ok(Command::PrepareInvitations(config)) => assert_eq!(config.leader, "Chef"),
            _ => panic!("la préparation des invitations n’a pas été demandée"),
        }
        assert!(ui.pending);
        assert!(!ui.listener.is_active());
    }

    #[test]
    fn clicking_a_field_captures_after_pause_and_resumes_saved_bindings() {
        let ctx = egui::Context::default();
        let (mut ui, commands) = test_interface(&ctx);
        ui.draft.keyboard.next = "Alt+F1".into();
        ui.saved = ui.draft.clone();
        ui.listener = ListenerState::Active;
        let frame = |ui: &mut Interface, events| {
            run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 770.0))),
                    events,
                    ..Default::default()
                },
                |ctx| ui.render(ctx),
            )
        };
        let output = frame(&mut ui, vec![]);
        let pos = bounds(&output, &ui.draft.keyboard.next).unwrap().center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut ui, vec![egui::Event::PointerMoved(pos), button(true)]);
        frame(&mut ui, vec![button(false)]);
        assert!(matches!(commands.try_recv(), Ok(Command::Stop)));

        let shortcut = |pressed| egui::Event::Key {
            key: egui::Key::ArrowDown,
            physical_key: Some(egui::Key::ArrowDown),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        };
        frame(&mut ui, vec![shortcut(true)]);
        assert_eq!(ui.draft, ui.saved);
        frame(&mut ui, vec![shortcut(false)]);
        ui.pending = false;
        ui.listener = ListenerState::Paused;
        frame(&mut ui, vec![shortcut(true)]);
        assert_eq!(ui.draft.keyboard.next, "Shift+Down");
        assert!(ui.capture.is_none());
        match commands.try_recv() {
            Ok(Command::Start(config)) => {
                assert_eq!(config.bindings, ui.saved.compile().unwrap().bindings);
            }
            _ => panic!("la bascule précédente n'a pas été réactivée"),
        }
    }

    #[test]
    fn dashboard_renders_detected_character_and_controls_at_minimum_width() {
        let ctx = egui::Context::default();
        let (mut ui, _commands) = test_interface(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(760.0, 540.0));
        let output = run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| ui.render(ctx),
        );
        for label in [
            "Exemple-Doku",
            "Sadida",
            "Activer les raccourcis",
            "Enregistrer",
            "RACCOURCI",
            "Copier les invitations",
            "CHEF DU GROUPE",
        ] {
            assert!(
                output.shapes.iter().any(|entry| {
                    if let Shape::Text(text) = &entry.shape {
                        text.galley.text() == label
                            && screen.contains_rect(text.visual_bounding_rect())
                    } else {
                        false
                    }
                }),
                "libellé absent ou rogné : {label}"
            );
        }
        assert!(bounds(&output, "CLAVIER").is_none());
        assert!(bounds(&output, "SOURIS").is_none());
        assert!(bounds(&output, "Bascule de fenêtres").is_none());
        let sadida_portrait = ui.portraits.for_class("Sadida").unwrap();
        let sadida = sadida_portrait.id();
        let source_size = sadida_portrait.resolution_vec2();
        assert!(
            output.shapes.iter().any(|entry| matches!(
                &entry.shape,
                Shape::Rect(rect) if rect.fill_texture_id() == sadida
                    && screen.contains_rect(rect.rect)
                    && rect.rect.width() <= source_size.x
                    && rect.rect.height() <= source_size.y
            )),
            "portrait absent ou agrandi au-delà de sa résolution native"
        );

        #[cfg(target_os = "macos")]
        {
            assert!(bounds(&output, "Ouvrir Accessibilité").is_none());
            ui.accessibility_blocked = true;
            let blocked = run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| ui.render(ctx),
            );
            let button = bounds(&blocked, "Ouvrir Accessibilité").expect("bouton du bandeau");
            let message =
                bounds(&blocked, crate::platform::AX_PERMISSION).expect("message du bandeau");
            assert!(message.right() < button.left());
            assert!(button.right() > screen.right() - 70.0);
            assert!((message.center().y - button.center().y).abs() < 5.0);
        }
    }
}
