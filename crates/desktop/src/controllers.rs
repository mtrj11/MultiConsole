use eframe::egui::{self, RichText};
use frontend_core::{KeyboardControls, WiiControls, WiiDevice, KEY_BUTTONS};

pub(crate) fn passthrough_help(ui: &mut egui::Ui) {
    ui.colored_label(
        egui::Color32::LIGHT_YELLOW,
        "Experimental. Adapter compatibility varies.",
    );
    ui.label("Requires a compatible USB Bluetooth adapter with libusbK installed. The adapter will be unavailable to other Bluetooth devices.");
    ui.label("Launch a Wii game, press F12, then press SYNC on each remote in order.");
    ui.label("Supports up to four remotes. Test them in the game; the input tester cannot read passthrough. Pointing needs a powered sensor bar.");
    ui.hyperlink_to(
        "Adapter and Windows driver setup guide",
        "https://wiki.dolphin-emu.org/index.php?title=Bluetooth_Passthrough",
    );
    ui.collapsing("Compatibility and saves", |ui| {
        ui.label("A DolphinBar cannot be used for Bluetooth passthrough. Keep ordinary Bluetooth devices on your built-in adapter.");
        ui.label("Some adapters require a firmware download on first use. Game-import scans do not cover that download.");
        ui.label("Pairing is stored per game in this app. You may need to sync again on each game's first launch. Use the game's own save feature in passthrough mode instead of emulator save states. Never load a save state made in the other Bluetooth mode.");
    });
}

fn bindings(ui: &mut egui::Ui, id: &str, keys: &mut [String; 16], sticks: &mut [String; 8]) {
    ui.label("These are RetroArch button names. Stick keys use full deflection.");
    ui.label("Use lowercase letters, digits, arrows, enter, space, tab, modifiers (lshift/rshift, lctrl/rctrl, lalt/ralt), or nul. Hold F12 for hotkeys, e.g. F12 + F1 for the menu. Wii Bluetooth passthrough uses F11 + F1 instead.");
    egui::Grid::new(id).num_columns(2).show(ui, |ui| {
        for (button, key) in KEY_BUTTONS.iter().zip(keys) {
            ui.label(button.to_uppercase());
            ui.add(egui::TextEdit::singleline(key).desired_width(110.0));
            ui.end_row();
        }
        for (label, key) in [
            "Left stick: left",
            "Left stick: right",
            "Left stick: up",
            "Left stick: down",
            "Right stick: left",
            "Right stick: right",
            "Right stick: up",
            "Right stick: down",
        ]
        .iter()
        .zip(sticks)
        {
            ui.label(*label);
            ui.add(egui::TextEdit::singleline(key).desired_width(110.0));
            ui.end_row();
        }
    });
}

/// Returns true only when the user explicitly saves the draft.
pub fn show(
    ui: &mut egui::Ui,
    draft: &mut WiiControls,
    keyboard: &mut KeyboardControls,
    guide: &mut crate::controller_guide::Guide,
    dirty: bool,
) -> bool {
    let mut save = false;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                dirty,
                egui::Button::new(RichText::new("Save controls").strong()),
            )
            .clicked()
        {
            save = true;
        }
        ui.label(if dirty { "Unsaved changes" } else { "Saved" });
        ui.small("Applies next launch.");
    });
    ui.separator();
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.label(RichText::new("Wii controls").size(20.0).strong());
        ui.label("Choose a controller for each player.");
        ui.checkbox(&mut draft.enabled, "Enable these Wii controls");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Keyboard + motion").clicked() { *draft = WiiControls::keyboard_preset(); }
            if ui.button("Wii Remote").clicked() { *draft = WiiControls { enabled: true, ..Default::default() }; }
            if ui.button("Gamepad + Nunchuk").clicked() {
                *draft = WiiControls { enabled: true, ports: [WiiDevice::Nunchuk, WiiDevice::Disconnected, WiiDevice::Disconnected, WiiDevice::Disconnected], pointer_mode: 0, ..Default::default() };
            }
        });
        let was_passthrough = draft.bluetooth_passthrough;
        ui.horizontal_wrapped(|ui| {
            ui.label("Connection mode:");
            ui.selectable_value(&mut draft.bluetooth_passthrough, false, "Standard");
            ui.selectable_value(&mut draft.bluetooth_passthrough, true, "USB Bluetooth passthrough");
        });
        if draft.bluetooth_passthrough != was_passthrough {
            if draft.bluetooth_passthrough { draft.enable_bluetooth_passthrough(); }
            else { let _ = draft.enable_real_remotes(1); }
        }
        ui.separator();
        if draft.bluetooth_passthrough || draft.ports.contains(&WiiDevice::RealRemote) {
            ui.checkbox(&mut draft.sensor_bar_top, "Sensor bar is above the screen");
        }
        if draft.bluetooth_passthrough {
            passthrough_help(ui);
        } else {
        ui.label(RichText::new("Players").size(20.0).strong());
        for (i, port) in draft.ports.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("Player {}", i+1));
                egui::ComboBox::from_id_salt(("wii_port", i)).width(290.0).selected_text(port.label()).show_ui(ui, |ui| {
                    for device in WiiDevice::ALL { ui.selectable_value(port, device, device.label()); }
                });
            });
        }
        draft.normalize_mouse_pointer();
        let real = draft.ports.contains(&WiiDevice::RealRemote);
        if real {
            ui.separator();
            ui.label(RichText::new("Physical Wii Remotes").strong());
            ui.checkbox(&mut draft.continuous_scan, "Reconnect Wii Remotes automatically");
            ui.label("Launch a Wii game, then press SYNC. Set a DolphinBar to Mode 4. Use a sensor bar, or enable mouse pointing in Wii Remote setup.");
            ui.label("Plug a Nunchuk into its player’s remote when needed. It connects automatically.");
            ui.colored_label(egui::Color32::LIGHT_YELLOW, "Open Wii Remote setup for connection steps and input tests.");
            ui.hyperlink_to("Real Wii Remote connection guide", "https://dolphin-emu.org/docs/guides/configuring-controllers/#Real_Wii_Remote");
        }
        ui.separator();
        if !draft.ports[0].supports_motion() || draft.pointer_mode != 0 { draft.keyboard_motion = false; }
        ui.collapsing("Keyboard and gamepad controls", |ui| {
        ui.label(RichText::new("Pointer and sticks").strong());
        ui.label("For keyboard and gamepad play.");
        let motion_supported = draft.ports[0].supports_motion();
        if !motion_supported { draft.keyboard_motion = false; }
        if ui.add_enabled(motion_supported, egui::Checkbox::new(&mut draft.keyboard_motion, "Keyboard pointer and swing controls")).on_hover_text("Select an emulated Wii Remote for Player 1 to use keyboard motion.").changed() && draft.keyboard_motion {
            draft.keyboard_enabled = true;
            draft.pointer_mode = 0;
        }
        if draft.keyboard_motion {
            let (a, b) = if draft.ports[0] == WiiDevice::Sideways { (2, 3) } else { (0, 1) };
            ui.label(format!("Pointer: {} + {}/{}/{}/{}. Swing: release {} and use the direction keys. Shake: {}. Wii Sports title: {} + {}.", draft.keys[14].to_uppercase(), draft.stick_keys[6].to_uppercase(), draft.stick_keys[4].to_uppercase(), draft.stick_keys[7].to_uppercase(), draft.stick_keys[5].to_uppercase(), draft.keys[14].to_uppercase(), draft.keys[13].to_uppercase(), draft.keys[a].to_uppercase(), draft.keys[b].to_uppercase()));
        }
        egui::ComboBox::from_id_salt("wii_pointer").selected_text(["Right stick: relative", "Right stick: absolute", "Mouse"][usize::from(draft.pointer_mode.min(2))]).show_ui(ui, |ui| {
            for (i, label) in ["Right stick: relative", "Right stick: absolute", "Mouse"].iter().enumerate() { ui.selectable_value(&mut draft.pointer_mode, i as u8, *label); }
        });
        if draft.pointer_mode != 0 { draft.keyboard_motion = false; }
        ui.add(egui::Slider::new(&mut draft.pointer_offset, -50..=50).text("Pointer vertical offset"));
        ui.add(egui::Slider::new(&mut draft.pointer_yaw, 1..=100).text("Pointer horizontal range"));
        ui.add(egui::Slider::new(&mut draft.pointer_pitch, 1..=100).text("Pointer vertical range"));
        ui.add(egui::Slider::new(&mut draft.deadzone_percent, 0..=50).text("Gamepad dead zone (%)"));
        ui.collapsing("Player 1 keyboard bindings", |ui| {
            ui.checkbox(&mut draft.keyboard_enabled, "Use custom keybinds for Wii Player 1");
            if !draft.keyboard_enabled { draft.keyboard_motion = false; }
            ui.label("Hold F12 for emulator shortcuts. F12 + F1 opens the menu.");
            ui.label("Bindings use RetroPad button names. With Remote + Nunchuk: A/B = Wii A/B, X/Y = C/Z, L/R = minus/plus, L2/R2 = Nunchuk/Remote shake, R3 = Home; Select/Start = 2/1.");
            ui.label("Wii gamepad remapping is not available yet.");
            bindings(ui, "wii_keys", &mut draft.keys, &mut draft.stick_keys);
        });
        });
        }
        ui.separator();
        ui.collapsing("Advanced settings and backups", |ui| {
            ui.label("Changes made in-game are temporary while these controls are enabled.");
            ui.label("Previous Dolphin input files are saved with a .before-multiconsole suffix. To restore them, disable these controls and restore the backups before launching.");
        });
        guide.wii_reference(ui);
        guide.nunchuk(ui,draft);
        ui.collapsing("Advanced keyboard defaults", |ui| {
        ui.label(RichText::new("Keyboard controls").size(20.0).strong());
        ui.checkbox(&mut keyboard.enabled, "Enable keyboard controls for Player 1");
        ui.collapsing("N64 and GameCube keyboard guide", |ui| {
            let k = &keyboard.keys;
            let stick = &keyboard.stick_keys;
            ui.label(format!("N64 (Mupen64Plus-Next defaults): A = {}, B = {}, Start = {}, Z trigger = {}, L/R = {}/{}.", k[1].to_uppercase(), k[3].to_uppercase(), k[5].to_uppercase(), k[12].to_uppercase(), k[10].to_uppercase(), k[11].to_uppercase()));
            ui.label(format!("GameCube (Dolphin defaults): A/B = {}/{}, X/Y = {}/{}, Start = {}, Z = {}, L/R triggers = {}/{}.", k[0].to_uppercase(), k[1].to_uppercase(), k[2].to_uppercase(), k[3].to_uppercase(), k[5].to_uppercase(), k[11].to_uppercase(), k[12].to_uppercase(), k[13].to_uppercase()));
            ui.label(format!("Move up/left/down/right: {}/{}/{}/{}. C buttons / C stick: {}/{}/{}/{} (top-row numbers by default, not numpad). Core-specific remapping can change these meanings.", stick[2].to_uppercase(), stick[0].to_uppercase(), stick[3].to_uppercase(), stick[1].to_uppercase(), stick[6].to_uppercase(), stick[4].to_uppercase(), stick[7].to_uppercase(), stick[5].to_uppercase()));
            ui.label("Click inside the game window before using your keyboard.");
        });
        ui.label("Fallback keyboard controls for RetroArch games. Saved console profiles and Wii keybinds take priority.");
        ui.collapsing("Edit keyboard buttons and sticks", |ui| {
            bindings(ui, "general_keys", &mut keyboard.keys, &mut keyboard.stick_keys);
        });
        });

    });
    save
}
