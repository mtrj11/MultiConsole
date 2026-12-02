use eframe::egui::{self, Color32, ColorImage, TextureHandle};

/// Player order is always visible, including slots that are not in use.
pub fn grid(ui: &mut egui::Ui, id: &str, mut body: impl FnMut(&mut egui::Ui, usize)) {
    let columns = ((ui.available_width() + 8.0) / 218.0)
        .floor()
        .clamp(1.0, 4.0) as usize;
    ui.push_id(id, |ui| {
        for row in (0..4).step_by(columns) {
            ui.columns(columns, |uis| {
                for (column, ui) in uis.iter_mut().enumerate() {
                    let player = row + column;
                    if player >= 4 {
                        break;
                    }
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_min_width((ui.available_width() - 2.0).max(0.0));
                        ui.strong(format!("Player {}", player + 1));
                        body(ui, player);
                    });
                }
            });
            ui.add_space(8.0);
        }
    });
}

pub fn remote(ui: &mut egui::Ui, active: bool, nunchuk: bool) {
    let texture_id = egui::Id::new("wii_player_card_texture");
    let texture = ui
        .ctx()
        .data_mut(|data| data.get_temp::<TextureHandle>(texture_id));
    let texture = texture.or_else(|| {
        let image = image::load_from_memory(include_bytes!(
            "../../../resources/controller-guides/wii-front.png"
        ))
        .ok()?
        .into_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let texture = ui.ctx().load_texture(
            "Wii Remote player card",
            ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
            Default::default(),
        );
        ui.ctx()
            .data_mut(|data| data.insert_temp(texture_id, texture.clone()));
        Some(texture)
    });
    ui.vertical_centered(|ui| {
        if let Some(texture) = texture {
            ui.add(egui::Image::new(&texture).fit_to_exact_size(egui::vec2(67.5, 120.0)).tint(if active { Color32::WHITE } else { Color32::from_gray(75) }))
                .on_hover_text("Wiimote model by CrispyFace · adapted under CC BY 4.0. See Controls → Wii button guide for credits.");
        }
        if nunchuk { ui.small("Nunchuk attached"); }
    });
}

pub fn status(ui: &mut egui::Ui, ready: bool, text: &str) {
    ui.colored_label(
        if ready {
            Color32::LIGHT_GREEN
        } else {
            ui.visuals().text_color()
        },
        text,
    );
}
