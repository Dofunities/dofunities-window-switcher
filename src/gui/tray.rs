use eframe::egui::{self, ViewportCommand};
use std::sync::{
    Arc,
    mpsc::{self, Receiver},
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

#[cfg(windows)]
pub(super) const REDUCE_LABEL: &str = "Réduire dans la zone de notification";
#[cfg(target_os = "macos")]
pub(super) const REDUCE_LABEL: &str = "Réduire dans la barre des menus";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Open,
    Quit,
}

pub(super) struct Tray {
    _icon: TrayIcon,
    actions: Receiver<Action>,
}

impl Tray {
    pub(super) fn new(ctx: &egui::Context) -> Result<Self, String> {
        let image = image::load_from_memory(include_bytes!("../../assets/app-icon.png"))
            .map_err(|error| format!("Impossible de charger l’icône de notification : {error}"))?
            .into_rgba8();
        let (width, height) = image.dimensions();
        let icon = Icon::from_rgba(image.into_raw(), width, height)
            .map_err(|error| format!("Icône de notification invalide : {error}"))?;
        let menu = Menu::new();
        let open = MenuItem::new("Ouvrir", true, None);
        let quit = MenuItem::new("Quitter", true, None);
        menu.append_items(&[&open, &quit])
            .map_err(|error| format!("Impossible de créer le menu de notification : {error}"))?;
        let icon = TrayIconBuilder::new()
            .with_tooltip(super::APP_TITLE)
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|error| format!("Impossible de créer l’icône de notification : {error}"))?;

        let (tx, actions) = mpsc::channel();
        let menu_tx = tx.clone();
        let menu_ctx = ctx.clone();
        let open_id = open.id().clone();
        let quit_id = quit.id().clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let action = if event.id == open_id {
                Some(Action::Open)
            } else if event.id == quit_id {
                Some(Action::Quit)
            } else {
                None
            };
            if let Some(action) = action {
                let _ = menu_tx.send(action);
                menu_ctx.request_repaint();
            }
        })));
        let tray_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                let _ = tx.send(Action::Open);
                tray_ctx.request_repaint();
            }
        }));
        Ok(Self {
            _icon: icon,
            actions,
        })
    }

    pub(super) fn next_action(&self) -> Option<Action> {
        self.actions.try_recv().ok()
    }
}

pub(super) fn handle_window(
    ctx: &egui::Context,
    quitting: &mut bool,
    close_confirmation_open: &mut bool,
    action: Option<Action>,
) {
    if action == Some(Action::Quit) {
        *quitting = true;
        *close_confirmation_open = false;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    } else if action == Some(Action::Open) {
        *close_confirmation_open = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }
    if !*quitting && ctx.input(|input| input.viewport().close_requested()) {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        *close_confirmation_open = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_hides_open_restores_and_quit_really_closes() {
        let ctx = egui::Context::default();
        let mut quitting = false;
        let mut close_confirmation_open = false;
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events = vec![egui::ViewportEvent::Close];
        let pass = |input, action, quitting: &mut bool, close_confirmation_open: &mut bool| {
            let output = ctx.run_pass(input, |ctx| {
                handle_window(ctx, quitting, close_confirmation_open, action);
            });
            let commands = output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .clone();
            output.drop_without_applying_deltas();
            commands
        };

        let commands = pass(
            input.clone(),
            None,
            &mut quitting,
            &mut close_confirmation_open,
        );
        assert!(commands.contains(&ViewportCommand::CancelClose));
        assert!(!commands.contains(&ViewportCommand::Visible(false)));
        assert!(close_confirmation_open);
        assert!(!quitting);

        let commands = pass(
            egui::RawInput::default(),
            Some(Action::Open),
            &mut quitting,
            &mut close_confirmation_open,
        );
        assert!(commands.contains(&ViewportCommand::Visible(true)));
        assert!(commands.contains(&ViewportCommand::Focus));
        assert!(!close_confirmation_open);

        let commands = pass(
            egui::RawInput::default(),
            Some(Action::Quit),
            &mut quitting,
            &mut close_confirmation_open,
        );
        assert!(commands.contains(&ViewportCommand::Close));
        assert!(quitting);
        let commands = pass(input, None, &mut quitting, &mut close_confirmation_open);
        assert!(!commands.contains(&ViewportCommand::CancelClose));
    }
}
