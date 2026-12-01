use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use frontend_core::Game;

pub fn body(
    ui: &mut egui::Ui,
    game: &Game,
    width: f32,
    selected: bool,
    texture: Option<&egui::TextureHandle>,
) -> egui::Response {
    let artwork_height = width * 0.62;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, artwork_height + 48.0),
        egui::Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &game.title));
    let painter = ui.painter();
    let shell = Rect::from_min_size(rect.min, Vec2::new(width, artwork_height));
    let accent = Color32::from_rgb(117, 226, 182);
    let edge = if selected || response.has_focus() {
        accent
    } else if response.hovered() {
        Color32::from_rgb(118, 137, 158)
    } else {
        Color32::from_rgb(62, 75, 91)
    };
    painter.rect_filled(shell, 8, Color32::from_rgb(42, 51, 64));
    painter.rect_stroke(
        shell,
        8,
        Stroke::new(
            if selected || response.has_focus() {
                2.0_f32
            } else {
                1.0_f32
            },
            edge,
        ),
        egui::StrokeKind::Inside,
    );
    for offset in [0.0, 4.0, 8.0] {
        let y = shell.top() + 9.0 + offset;
        painter.line_segment(
            [
                Pos2::new(shell.left() + 11.0, y),
                Pos2::new(shell.left() + 31.0, y),
            ],
            Stroke::new(1.0_f32, Color32::from_rgb(79, 93, 111)),
        );
        painter.line_segment(
            [
                Pos2::new(shell.right() - 31.0, y),
                Pos2::new(shell.right() - 11.0, y),
            ],
            Stroke::new(1.0_f32, Color32::from_rgb(79, 93, 111)),
        );
    }
    let label = Rect::from_min_max(
        shell.min + Vec2::new(12.0, 26.0),
        shell.max - Vec2::new(12.0, 12.0),
    );
    painter.rect_filled(label, 3, Color32::from_rgb(20, 27, 36));
    if let Some(texture) = texture {
        let size = texture.size_vec2();
        let fitted = size * (label.width() / size.x).min(label.height() / size.y);
        let target = Rect::from_center_size(label.center(), fitted);
        painter.image(
            texture.id(),
            target,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let icon =
            Rect::from_center_size(label.center() - Vec2::new(0.0, 7.0), Vec2::new(43.0, 30.0));
        painter.rect_stroke(
            icon,
            3,
            Stroke::new(1.5_f32, Color32::from_rgb(104, 125, 145)),
            egui::StrokeKind::Inside,
        );
        painter.rect_filled(
            Rect::from_min_size(icon.min + Vec2::new(6.0, 6.0), Vec2::new(31.0, 11.0)),
            2,
            Color32::from_rgb(53, 83, 85),
        );
        painter.text(
            Pos2::new(label.center().x, label.bottom() - 8.0),
            egui::Align2::CENTER_BOTTOM,
            "NO THUMBNAIL",
            egui::FontId::proportional(9.0),
            Color32::from_rgb(137, 155, 173),
        );
    }
    painter.text(
        Pos2::new(shell.center().x, shell.top() + 13.0),
        egui::Align2::CENTER_CENTER,
        game.system.to_uppercase(),
        egui::FontId::proportional(10.0),
        accent,
    );
    let mut job = egui::text::LayoutJob::simple(
        game.title.clone(),
        egui::FontId::proportional(14.0),
        Color32::from_rgb(235, 241, 248),
        width - 4.0,
    );
    job.wrap.max_rows = 2;
    job.halign = egui::Align::Center;
    let title = painter.layout_job(job);
    painter.galley(
        Pos2::new(rect.center().x, shell.bottom() + 9.0),
        title,
        Color32::WHITE,
    );
    response
}
