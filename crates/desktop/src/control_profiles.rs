use crate::gamepad_input::{Capture, Monitor, Snapshot};
use eframe::egui;
use frontend_core::control_profiles::{self, Console, Device, Profile};
use std::time::{Duration, Instant};

pub fn console_options(ui: &mut egui::Ui, system: &str, controls: &mut Console) {
    if system != "ps1" {
        return;
    }
    ui.checkbox(&mut controls.ps1_dualshock, "Use DualShock (analog sticks)")
        .on_hover_text("To toggle analog mode in-game, hold Start + Select + L1 + L2 + R1 + R2 for one second.");
    ui.small("Leave off for games that require a digital controller.");
    ui.checkbox(
        &mut controls.ps1_multitap,
        "Multitap on Port 1 (up to 4 players)",
    );
    ui.small("Enable only for games with Multitap support. Players 1–4 use slots A–D on Port 1.");
}

#[derive(Default)]
pub struct Editor {
    profile: String,
    draft: Option<Profile>,
    capturing: Option<usize>,
    guided: bool,
    monitor: Monitor,
    device: Option<u32>,
    gate: Capture,
    started: Option<Instant>,
    error: Option<String>,
    guide: crate::controller_guide::Guide,
    reveal_draft: u8,
}
pub enum Save {
    Players,
    Profile(Box<Profile>),
}
impl Editor {
    pub fn editing(&self) -> bool {
        self.draft.is_some()
    }
    pub fn profile_actions(&mut self, ui: &mut egui::Ui, controls: &Console) -> Option<Save> {
        let draft = self.draft.as_ref()?;
        let dirty = controls.profiles.iter().find(|p| p.id == draft.id) != Some(draft);
        let validation = draft.validate();
        let mut save = None;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    validation.is_ok() && self.capturing.is_none(),
                    egui::Button::new("Save profile"),
                )
                .on_disabled_hover_text(validation.as_ref().err().map_or(
                    "Finish or stop mapping before saving.".to_owned(),
                    |error| error.to_string(),
                ))
                .clicked()
            {
                save = Some(Save::Profile(Box::new(draft.clone())));
            }
            cancel = ui.button("Cancel").clicked();
            ui.small(if dirty {
                "Unsaved changes"
            } else {
                "No changes"
            });
        });
        if cancel {
            self.draft = None;
            self.capturing = None;
            self.guided = false;
            self.gate.reset();
        }
        save
    }
    pub fn profile_saved(&mut self, id: String) {
        self.profile = id;
        self.draft = None;
        self.capturing = None;
        self.gate.reset();
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn stop_test(&mut self) {
        self.monitor.stop();
        self.started = None;
        self.capturing = None;
        self.gate.reset();
    }
    fn begin(&mut self, profile: Profile) {
        self.draft = Some(profile);
        self.capturing = None;
        self.guided = false;
        self.gate.reset();
        // The first frame still contains the clicked profile list; the next
        // frame removes it. Scroll again after that layout change.
        self.reveal_draft = 2;
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        system: &str,
        controls: &mut Console,
        fallback: &frontend_core::KeyboardControls,
    ) -> Option<Save> {
        controls.initialize(system, fallback);
        if self.started.is_none() {
            self.started = Some(Instant::now());
            if let Err(error) = self.monitor.start() {
                self.error = Some(error);
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(40));
        let snapshot = self.monitor.poll().cloned();
        if let Some(error) = snapshot
            .as_ref()
            .and_then(|s| s.error.as_ref())
            .or(self.error.as_ref())
        {
            ui.colored_label(egui::Color32::LIGHT_YELLOW, error);
            if ui.button("Retry controller detection").clicked() {
                self.monitor.stop();
                self.device = None;
                self.gate.reset();
                self.error = self.monitor.start().err();
            }
        }
        let mut save = None;
        if self.draft.is_none() {
            ui.checkbox(&mut controls.enabled, "Use saved profiles for local play");
            ui.small("Choose a saved layout and device for each player. Edit layout to change its buttons.");
            if matches!(system, "n64" | "gamecube") {
                ui.small("N64 and GameCube online play supports one player per PC. Guest controls are set in Multiplayer.");
            }
            egui::CollapsingHeader::new("Controller status and input test")
                .id_salt((system, "device_test"))
                .show(ui, |ui| match snapshot.as_ref() {
                    Some(state) if !state.pads.is_empty() => {
                        for pad in &state.pads {
                            ui.label(format!(
                                "{} · {} · {}",
                                pad.index + 1,
                                pad.name,
                                if pad.mapped {
                                    "Connected"
                                } else {
                                    "Unsupported gamepad mapping"
                                }
                            ));
                            if pad.mapped {
                                if pad.active.is_empty() {
                                    ui.small("Input test: press a button or move a stick.");
                                } else {
                                    ui.colored_label(
                                        egui::Color32::LIGHT_GREEN,
                                        format!(
                                            "Input received · {} control(s) active",
                                            pad.active.len()
                                        ),
                                    );
                                }
                            }
                        }
                        ui.small("Choose a saved profile or create a new one below.");
                    }
                    Some(state) if state.error.is_none() => {
                        ui.label("No controller connected.");
                    }
                    None => {
                        ui.label("Looking for controllers…");
                    }
                    _ => {}
                });
            ui.strong("Players on this PC");
            if matches!(system, "gb" | "gbc" | "gba") {
                ui.small("One player per game. Link-cable multiplayer is not supported here.");
            } else if system == "psp" {
                ui.small("One player per game. PSP wireless multiplayer is not connected to the launcher lobby.");
            }
            if system == "ps1" {
                ui.collapsing("Controller type and Multitap", |ui| {
                    console_options(ui, system, controls)
                });
            }
            for index in 0..control_profiles::max_players(system) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Player {}", index + 1));
                    let name = controls
                        .profile(index)
                        .map(|p| p.name.as_str())
                        .unwrap_or("Not playing");
                    egui::ComboBox::from_id_salt((system, "player_profile", index))
                        .width(180.0)
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut controls.players[index].profile,
                                None,
                                "Not playing",
                            );
                            for profile in &controls.profiles {
                                ui.selectable_value(
                                    &mut controls.players[index].profile,
                                    Some(profile.id.clone()),
                                    &profile.name,
                                );
                            }
                        });
                    if let Some(profile) = controls.profile(index).cloned() {
                        if ui.small_button("Edit layout").clicked() {
                            self.begin(profile.clone());
                        }
                        if profile.device != Device::Keyboard {
                            let selected = snapshot.as_ref().and_then(|s| {
                                s.pads
                                    .iter()
                                    .find(|p| p.index == controls.players[index].controller)
                            });
                            let label = selected
                                .map(|p| format!("{} · {}", p.index + 1, p.name))
                                .unwrap_or_else(|| {
                                    format!(
                                        "Controller {} · not detected",
                                        controls.players[index].controller + 1
                                    )
                                });
                            egui::ComboBox::from_id_salt((system, "controller_index", index))
                                .width(230.0)
                                .selected_text(label)
                                .show_ui(ui, |ui| {
                                    if let Some(snapshot) = &snapshot {
                                        for pad in
                                            snapshot.pads.iter().filter(|p| p.index < 4 && p.mapped)
                                        {
                                            ui.selectable_value(
                                                &mut controls.players[index].controller,
                                                pad.index,
                                                format!("{} · {}", pad.index + 1, pad.name),
                                            );
                                        }
                                    }
                                    if snapshot.as_ref().is_none_or(|s| s.pads.is_empty()) {
                                        ui.label("Connect a controller, then select it here.");
                                    }
                                });
                        }
                    }
                });
            }
            if (0..4)
                .filter(|&i| {
                    controls
                        .profile(i)
                        .is_some_and(|p| p.device == Device::Keyboard)
                })
                .count()
                > 1
            {
                ui.colored_label(egui::Color32::LIGHT_YELLOW, "Shared keyboard: each player needs different keys, even when using separate keyboards.");
            }
            ui.small("After reconnecting, check each player’s selected controller.");
            if controls.enabled {
                if let Err(error) = controls.validate_players() {
                    ui.colored_label(egui::Color32::LIGHT_YELLOW, error);
                }
            }
            save = ui
                .add_enabled(self.draft.is_none(), egui::Button::new("Save player setup"))
                .clicked()
                .then_some(Save::Players);
            ui.separator();
            ui.collapsing("Manage saved layouts", |ui| {
                if !controls.profiles.iter().any(|p| p.id == self.profile) {
                    self.profile = controls.profiles[0].id.clone();
                }
                ui.add_enabled_ui(self.draft.is_none(), |ui| {
                    egui::ComboBox::from_id_salt((system, "saved_profile"))
                        .selected_text(
                            controls
                                .profiles
                                .iter()
                                .find(|p| p.id == self.profile)
                                .map(|p| p.name.as_str())
                                .unwrap_or("Choose profile"),
                        )
                        .show_ui(ui, |ui| {
                            for profile in &controls.profiles {
                                ui.selectable_value(
                                    &mut self.profile,
                                    profile.id.clone(),
                                    &profile.name,
                                );
                            }
                        });
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Edit profile").clicked() {
                            self.begin(
                                controls
                                    .profiles
                                    .iter()
                                    .find(|p| p.id == self.profile)
                                    .unwrap()
                                    .clone(),
                            );
                        }
                        if ui
                            .add_enabled(
                                controls.profiles.len() < 32,
                                egui::Button::new("Duplicate profile"),
                            )
                            .clicked()
                        {
                            let mut profile = controls
                                .profiles
                                .iter()
                                .find(|p| p.id == self.profile)
                                .unwrap()
                                .clone();
                            profile.id = next_id(controls);
                            profile.name = format!(
                                "{} copy",
                                profile.name.chars().take(40).collect::<String>()
                            );
                            self.begin(profile);
                        }
                        ui.menu_button("New profile", |ui| {
                            for device in [Device::Keyboard, Device::Xbox, Device::PlayStation] {
                                if ui
                                    .add_enabled(
                                        controls.profiles.len() < 32,
                                        egui::Button::new(device.label()),
                                    )
                                    .clicked()
                                {
                                    let mut profile = Profile::preset(system, device, fallback);
                                    profile.id = next_id(controls);
                                    profile.name = "Controller 1".into();
                                    self.begin(profile);
                                    ui.close_menu();
                                }
                            }
                        });
                    });
                });
                ui.small("Layouts are saved per console.");
            });
        }
        if let Some(mut draft) = self.draft.take() {
            let capture_at_frame_start = self.capturing;
            ui.separator();
            let heading = ui.heading("Map controller");
            if self.reveal_draft > 0 {
                heading.scroll_to_me(Some(egui::Align::Min));
                self.reveal_draft -= 1;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Profile name");
                ui.add_enabled(
                    self.capturing.is_none(),
                    egui::TextEdit::singleline(&mut draft.name)
                        .hint_text("Profile name")
                        .char_limit(64)
                        .desired_width(210.0),
                );
                ui.label(draft.device.label());
            });
            if draft.device != Device::Keyboard {
                self.device_picker(ui, snapshot.as_ref(), draft.device);
            }
            let selected_pad = snapshot.as_ref().and_then(|s| {
                s.pads
                    .iter()
                    .find(|p| p.mapped && Some(p.instance) == self.device)
            });
            let can_capture = draft.device == Device::Keyboard || selected_pad.is_some();
            if self.capturing.is_none()
                && ui
                    .add_enabled(can_capture, egui::Button::new("Start guided mapping"))
                    .clicked()
            {
                self.capturing = control_profiles::actions(system)
                    .iter()
                    .position(|a| !a.is_empty());
                self.guided = true;
                self.gate.reset();
            }
            if let Some(index) = self.capturing {
                let action = control_profiles::actions(system)[index];
                ui.strong(format!(
                    "{}: {action}",
                    if draft.device == Device::Keyboard {
                        "Press the key for"
                    } else if index >= 16 {
                        "Move the stick or press the control for"
                    } else {
                        "Press the button for"
                    }
                ));
                if draft.device == Device::Keyboard {
                    ui.small("Esc cancels this step.");
                    for event in ui
                        .input(|i| i.events.clone())
                        .into_iter()
                        .filter(|_| capture_at_frame_start == Some(index))
                    {
                        if let egui::Event::Key {
                            key,
                            physical_key,
                            pressed: true,
                            repeat: false,
                            modifiers,
                            ..
                        } = event
                        {
                            if key == egui::Key::Escape {
                                self.capturing = None;
                                break;
                            }
                            if modifiers.ctrl || modifiers.alt || modifiers.command {
                                continue;
                            }
                            if let Some(name) = keyboard_key(physical_key.unwrap_or(key)) {
                                *key_mut(&mut draft, index) = name;
                                self.advance(system, index);
                                break;
                            }
                        }
                    }
                    ui.input_mut(|i| {
                        i.events.retain(|e| {
                            !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_))
                        })
                    });
                } else {
                    ui.label("Release the controls, then press a button or move a stick.");
                    let pad = snapshot
                        .as_ref()
                        .and_then(|s| s.pads.iter().find(|p| Some(p.instance) == self.device));
                    if let Some(binding) = self.gate.feed(pad, self.started.unwrap().elapsed()) {
                        draft.pad[index] = binding;
                        self.advance(system, index);
                    }
                    if pad.is_none() {
                        ui.colored_label(
                            egui::Color32::LIGHT_YELLOW,
                            "Select a connected controller to continue.",
                        );
                    } else if self.capturing == Some(index) {
                        if self.gate.is_armed() {
                            ui.colored_label(
                                egui::Color32::LIGHT_GREEN,
                                "Ready — press one button or move one stick.",
                            );
                        } else {
                            ui.label("Release all buttons and center both sticks.");
                        }
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("Skip · keep current").clicked() {
                        self.advance(system, index);
                    }
                    if ui.button("Stop mapping").clicked() {
                        self.capturing = None;
                        self.gate.reset();
                    }
                });
            }
            self.guide.show(ui, system, self.capturing);
            ui.collapsing("Edit individual controls", |ui| {
                egui::Grid::new((system, "profile_review"))
                    .striped(true)
                    .show(ui, |ui| {
                        for (index, action) in control_profiles::actions(system)
                            .into_iter()
                            .enumerate()
                            .filter(|(_, a)| !a.is_empty())
                        {
                            ui.label(action);
                            ui.label(if draft.device == Device::Keyboard {
                                key_label(key_mut(&mut draft, index))
                            } else {
                                control_profiles::pad_label(draft.pad[index], draft.device).into()
                            });
                            if ui.button("Map").clicked() {
                                self.capturing = Some(index);
                                self.guided = false;
                                self.gate.reset();
                            }
                            if ui.small_button("Clear").clicked() {
                                if draft.device == Device::Keyboard {
                                    *key_mut(&mut draft, index) = "nul".into();
                                } else {
                                    draft.pad[index] = 0;
                                }
                            }
                            if draft.device == Device::Keyboard {
                                egui::ComboBox::from_id_salt((system, "special_key", index))
                                    .selected_text("Special key…")
                                    .show_ui(ui, |ui| {
                                        for (label, value) in [
                                            ("Left Shift", "lshift"),
                                            ("Right Shift", "rshift"),
                                            ("Left Ctrl", "lctrl"),
                                            ("Right Ctrl", "rctrl"),
                                            ("Left Alt", "lalt"),
                                            ("Right Alt", "ralt"),
                                            ("Tab", "tab"),
                                            ("Enter", "enter"),
                                            ("Space", "space"),
                                        ] {
                                            if ui
                                                .selectable_value(
                                                    key_mut(&mut draft, index),
                                                    value.into(),
                                                    label,
                                                )
                                                .changed()
                                            {
                                                self.capturing = None;
                                                self.gate.reset();
                                            }
                                        }
                                    });
                            }
                            ui.end_row();
                        }
                    });
            });
            let valid = draft.validate();
            if let Err(error) = &valid {
                ui.colored_label(egui::Color32::LIGHT_YELLOW, error);
            }
            self.draft = Some(draft);
        }
        ui.small("Changes apply next launch.");
        if matches!(system, "n64" | "gamecube") {
            ui.small("Original N64 and GameCube controllers require compatible USB adapters.");
        }
        save
    }
    fn advance(&mut self, system: &str, index: usize) {
        self.capturing = if self.guided {
            control_profiles::actions(system)
                .iter()
                .enumerate()
                .skip(index + 1)
                .find(|(_, a)| !a.is_empty())
                .map(|(i, _)| i)
        } else {
            None
        };
        self.gate.reset();
    }
    fn device_picker(&mut self, ui: &mut egui::Ui, snapshot: Option<&Snapshot>, device: Device) {
        let old = self.device;
        let selected =
            snapshot.and_then(|s| s.pads.iter().find(|p| Some(p.instance) == self.device));
        if selected.is_none() {
            self.device = None;
            self.gate.reset();
        }
        egui::ComboBox::from_id_salt("mapping_device")
            .selected_text(
                selected
                    .map(|p| p.name.as_str())
                    .unwrap_or("Choose connected controller"),
            )
            .show_ui(ui, |ui| {
                if let Some(snapshot) = snapshot {
                    for pad in &snapshot.pads {
                        if pad.mapped {
                            ui.selectable_value(
                                &mut self.device,
                                Some(pad.instance),
                                format!("{} · {}", pad.index + 1, pad.name),
                            );
                        } else {
                            ui.label(format!(
                                "{} · adapter needs a supported gamepad driver",
                                pad.name
                            ));
                        }
                    }
                }
            });
        if old != self.device {
            self.gate.reset();
        }
        if let Some(pad) = selected {
            let active = pad
                .active
                .iter()
                .map(|&b| control_profiles::pad_label(b, device))
                .collect::<Vec<_>>()
                .join(", ");
            ui.small(if active.is_empty() {
                if pad.neutral {
                    "Input test: idle — press a button to test".into()
                } else {
                    "Input test: center both sticks and release the triggers".into()
                }
            } else {
                format!("Input test: {active}")
            });
        } else {
            ui.label("Select a controller to begin mapping.");
        }
    }
}
pub fn key_label(key: &str) -> String {
    if key == "nul" {
        "Unassigned".into()
    } else {
        key.to_uppercase()
    }
}

fn next_id(controls: &Console) -> String {
    (1..)
        .map(|n| format!("custom-{n}"))
        .find(|id| !controls.profiles.iter().any(|p| &p.id == id))
        .unwrap()
}
pub fn commit_profile(controls: &mut Console, profile: Profile) {
    if let Some(existing) = controls.profiles.iter_mut().find(|p| p.id == profile.id) {
        *existing = profile;
    } else {
        controls.profiles.push(profile);
    }
}
fn key_mut(profile: &mut Profile, index: usize) -> &mut String {
    if index < 16 {
        &mut profile.keyboard.keys[index]
    } else {
        &mut profile.keyboard.stick_keys[index - 16]
    }
}
pub(crate) fn keyboard_key(key: egui::Key) -> Option<String> {
    match key {
        egui::Key::ArrowUp => Some("up".into()),
        egui::Key::ArrowDown => Some("down".into()),
        egui::Key::ArrowLeft => Some("left".into()),
        egui::Key::ArrowRight => Some("right".into()),
        egui::Key::Enter => Some("enter".into()),
        egui::Key::Space => Some("space".into()),
        egui::Key::Tab => Some("tab".into()),
        _ => {
            let text = key.name().to_ascii_lowercase();
            (text.len() == 1 && text.as_bytes()[0].is_ascii_alphanumeric()).then_some(text)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_cancel_and_profile_save_are_isolated() {
        let mut console = Console::default();
        console.initialize("n64", &Default::default());
        let original = console.profiles.clone();
        console.players[0].profile = Some("xbox".into());
        console.players[0].controller = 2;
        assert_eq!(console.profiles, original);
        let mut editor = Editor::default();
        editor.begin(original[1].clone());
        editor.draft.as_mut().unwrap().name = "Miles".into();
        editor.draft.as_mut().unwrap().pad[1] = 4;
        editor.reset();
        assert_eq!(console.profiles, original);
        let mut updated = original[1].clone();
        updated.name = "Miles".into();
        updated.pad[1] = 4;
        commit_profile(&mut console, updated.clone());
        assert_eq!(console.profiles[0], original[0]);
        assert_eq!(console.profiles[1], updated);
        assert_eq!(console.profiles[2], original[2]);
    }
}
