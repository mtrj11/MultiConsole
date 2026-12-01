use eframe::egui::{self, Color32, ColorImage, TextureHandle};
use std::{collections::HashMap, sync::OnceLock};

fn anchors() -> &'static serde_json::Value {
    static ANCHORS: OnceLock<serde_json::Value> = OnceLock::new();
    ANCHORS.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../resources/controller-guides/anchors.json"
        ))
        .expect("bundled controller anchors")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_cover_supported_controls_with_valid_projections() {
        for system in ["n64", "gamecube"] {
            for (index, label) in frontend_core::control_profiles::actions(system)
                .iter()
                .enumerate()
            {
                if label.is_empty() {
                    continue;
                }
                let anchor = &anchors()[system][index.to_string()];
                assert!(anchor.is_object(), "missing {system} {label}");
                assert!(matches!(anchor["view"].as_str(), Some("front" | "rear")));
                for axis in ["x", "y"] {
                    let value = anchor[axis].as_f64().unwrap();
                    assert!(
                        value.is_finite() && (0.0..=1.0).contains(&value),
                        "{system} {label} {axis}"
                    );
                }
            }
        }
        assert_eq!(anchors()["n64"]["12"]["view"], "rear");
        for key in ["11", "12", "13", "14", "15"] {
            assert_eq!(anchors()["gamecube"][key]["view"], "rear");
        }
        for key in ["c", "z", "up", "down", "left", "right", "shake"] {
            let a = &anchors()["nunchuk"][key];
            assert!(matches!(a["view"].as_str(), Some("front" | "rear")));
            for axis in ["x", "y"] {
                assert!((0.0..=1.0).contains(&a[axis].as_f64().unwrap()));
            }
        }
        assert_eq!(anchors()["wii"]["b"]["view"], "rear");
        for key in [
            "a", "b", "one", "two", "minus", "plus", "home", "up", "down", "left", "right",
        ] {
            for axis in ["x", "y"] {
                assert!((0.0..=1.0).contains(&anchors()["wii"][key][axis].as_f64().unwrap()));
            }
        }
    }
}

#[derive(Default)]
pub struct Guide {
    textures: HashMap<String, TextureHandle>,
    wii_action: usize,
    nunchuk_action: usize,
    nunchuk_capturing: bool,
    nunchuk_error: Option<String>,
}
impl Guide {
    pub fn show(&mut self, ui: &mut egui::Ui, system: &str, action: Option<usize>) {
        self.show_key(ui, system, action.map(|i| i.to_string()).as_deref());
    }

    pub fn wii_reference(&mut self, ui: &mut egui::Ui) {
        const BUTTONS: [(&str, &str); 11] = [
            ("a", "A"),
            ("b", "B trigger (underneath)"),
            ("one", "1"),
            ("two", "2"),
            ("minus", "Minus"),
            ("plus", "Plus"),
            ("home", "Home"),
            ("up", "D-pad up"),
            ("down", "D-pad down"),
            ("left", "D-pad left"),
            ("right", "D-pad right"),
        ];
        ui.collapsing("Wii Remote button guide", |ui| {
            egui::ComboBox::from_id_salt("wii_guide_button")
                .selected_text(BUTTONS[self.wii_action].1)
                .show_ui(ui, |ui| {
                    for (i, (_, name)) in BUTTONS.iter().enumerate() {
                        ui.selectable_value(&mut self.wii_action, i, *name);
                    }
                });
            self.show_key(ui, "wii", Some(BUTTONS[self.wii_action].0));
            ui.small("Button locations only.");
        });
    }

    pub fn cancel_capture(&mut self) {
        self.nunchuk_capturing = false;
    }

    pub fn nunchuk(&mut self, ui: &mut egui::Ui, draft: &mut frontend_core::WiiControls) {
        // Keyboard names are the frontend's KEY_BUTTONS order, not libretro numeric IDs.
        const ACTIONS: [(&str, &str, bool, usize); 7] = [
            ("c", "C button", false, 2),
            ("z", "Z trigger", false, 3),
            ("up", "Stick up", true, 2),
            ("down", "Stick down", true, 3),
            ("left", "Stick left", true, 0),
            ("right", "Stick right", true, 1),
            ("shake", "Shake", false, 12),
        ];
        let response=ui.collapsing("Nunchuk (optional)",|ui| {
            ui.label("Plug a Nunchuk into your Wii Remote when needed. No separate pairing is required.");
            egui::ComboBox::from_id_salt("nunchuk_guide_action").selected_text(ACTIONS[self.nunchuk_action].1).show_ui(ui,|ui|{
                for (i,(_,name,_,_)) in ACTIONS.iter().enumerate(){if ui.selectable_value(&mut self.nunchuk_action,i,*name).changed(){self.nunchuk_capturing=false;self.nunchuk_error=None;}}
            });
            self.show_key(ui,"nunchuk",Some(ACTIONS[self.nunchuk_action].0));
            let enabled=draft.enabled && draft.keyboard_enabled && !draft.bluetooth_passthrough && matches!(draft.ports[0],frontend_core::WiiDevice::Nunchuk|frontend_core::WiiDevice::MotionPlusNunchuk);
            if !enabled {self.nunchuk_capturing=false;ui.small("For keyboard mapping, select an emulated Remote + Nunchuk for Player 1 and enable custom keybinds.");return;}
            let (_,name,stick,index)=ACTIONS[self.nunchuk_action];
            if self.nunchuk_capturing {
                ui.strong(format!("Press the key you want for {name}. Esc cancels."));
                let events=ui.input(|i|i.events.clone());
                for event in events {if let egui::Event::Key {key,physical_key,pressed:true,repeat:false,modifiers,..}=event {
                    if key==egui::Key::Escape {self.nunchuk_capturing=false;break;}
                    if modifiers.ctrl||modifiers.alt||modifiers.command {continue;}
                    if let Some(value)=crate::control_profiles::keyboard_key(physical_key.unwrap_or(key)) {
                        let target=if stick{16+index}else{index};
                        if draft.keys.iter().chain(&draft.stick_keys).enumerate().any(|(i,k)|i!=target&&*k==value) {self.nunchuk_error=Some("Key already assigned. Choose another or clear its existing binding.".into());}
                        else {if stick{draft.stick_keys[index]=value;}else{draft.keys[index]=value;}self.nunchuk_capturing=false;self.nunchuk_error=None;}
                        break;
                    }
                }}
                ui.input_mut(|i|i.events.retain(|e|!matches!(e,egui::Event::Key{..}|egui::Event::Text(_))));
            }
            ui.horizontal(|ui| {
                ui.label("Player 1 keyboard:");let key=if stick{&mut draft.stick_keys[index]}else{&mut draft.keys[index]};
                ui.monospace(crate::control_profiles::key_label(key));
                if ui.button(if self.nunchuk_capturing{"Cancel mapping"}else{"Map this control"}).clicked(){self.nunchuk_capturing = !self.nunchuk_capturing;self.nunchuk_error=None;}
                if ui.small_button("Clear").clicked(){*key="nul".into();self.nunchuk_capturing=false;}
            });
            if let Some(error)=&self.nunchuk_error {ui.colored_label(Color32::LIGHT_YELLOW,error);}
            ui.small("Save controls to keep your keybinds. Physical Nunchuks use their own controls.");
        });
        if response.header_response.clicked() || response.body_returned.is_none() {
            self.cancel_capture();
        }
    }

    fn show_key(&mut self, ui: &mut egui::Ui, system: &str, action: Option<&str>) {
        let anchor = action.and_then(|i| anchors().get(system)?.get(i));
        let rear = anchor.and_then(|v| v.get("view")).and_then(|v| v.as_str()) == Some("rear");
        let key = format!("{system}-{rear}");
        if !self.textures.contains_key(&key) {
            let bytes: &[u8] = match (system, rear) {
                ("n64", false) => {
                    include_bytes!("../../../resources/controller-guides/n64-front.png")
                }
                ("n64", true) => {
                    include_bytes!("../../../resources/controller-guides/n64-rear.png")
                }
                ("gamecube", false) => {
                    include_bytes!("../../../resources/controller-guides/gamecube-front.png")
                }
                ("gamecube", true) => {
                    include_bytes!("../../../resources/controller-guides/gamecube-rear.png")
                }
                ("wii", false) => {
                    include_bytes!("../../../resources/controller-guides/wii-front.png")
                }
                ("wii", true) => {
                    include_bytes!("../../../resources/controller-guides/wii-rear.png")
                }
                ("nunchuk", false) => {
                    include_bytes!("../../../resources/controller-guides/nunchuk-front.png")
                }
                ("nunchuk", true) => {
                    include_bytes!("../../../resources/controller-guides/nunchuk-rear.png")
                }
                _ => return,
            };
            if let Ok(image) = image::load_from_memory(bytes) {
                let rgba = image.to_rgba8();
                let pixels = ColorImage::from_rgba_unmultiplied(
                    [rgba.width() as usize, rgba.height() as usize],
                    rgba.as_raw(),
                );
                self.textures.insert(
                    key.clone(),
                    ui.ctx().load_texture(&key, pixels, Default::default()),
                );
            }
        }
        if let Some(texture) = self.textures.get(&key) {
            let size = texture.size_vec2();
            let width = ui.available_width().min(280.0).min(280.0 * size.x / size.y);
            let response = ui.image((texture.id(), egui::vec2(width, width * size.y / size.x)));
            if let Some(anchor) = anchor {
                if let (Some(x), Some(y)) = (anchor["x"].as_f64(), anchor["y"].as_f64()) {
                    let center = response.rect.min
                        + egui::vec2(
                            x as f32 * response.rect.width(),
                            y as f32 * response.rect.height(),
                        );
                    let radius = (width * 0.03).clamp(5.0, 11.0);
                    ui.painter().circle_stroke(
                        center,
                        radius,
                        (3.0, Color32::from_rgb(255, 210, 75)),
                    );
                    ui.painter()
                        .circle_stroke(center, radius + 2.0, (1.0, Color32::BLACK));
                }
            }
            ui.small(if system == "nunchuk" {
                if rear {
                    "Stick side · Nunchuk"
                } else {
                    "Trigger side · C above Z"
                }
            } else if rear {
                "Rear view"
            } else {
                "Front view"
            });
        }
        ui.collapsing("Illustration credits", |ui| {
            if system=="nunchuk" {ui.small("Original model created for MultiConsole.");return;}
            ui.small("Models adapted for the control guides.");
            match system {
                "n64" => {ui.hyperlink_to("Lowpoly N64 Controller · morejpeg", "https://sketchfab.com/3d-models/lowpoly-n64-controller-5f987066e313499d941241f958883650");}
                "gamecube" => {ui.hyperlink_to("Nintendo GameCube Controller · Josevan Danusastra", "https://sketchfab.com/3d-models/nintendo-gamecube-controller-01d506e601b64668b82195e914af54f1");}
                "wii" => {ui.hyperlink_to("Wiimote · CrispyFace", "https://sketchfab.com/3d-models/wiimote-c582508978714059ae03db55ee3ad54c");}
                _ => {}
            }
            ui.hyperlink_to("CC BY 4.0 · models used with attribution", "https://creativecommons.org/licenses/by/4.0/");
        });
    }
}
