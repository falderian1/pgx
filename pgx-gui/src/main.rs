mod app;
mod config;
mod detail;
mod explain;
mod guard;
mod results;
mod schema_tree;
mod theme;
mod worker;

use eframe::egui;

fn main() -> eframe::Result {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("pgx")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([720.0, 480.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "pgx",
        native_options,
        Box::new(|cc| Ok(Box::new(app::PgxApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_renders_multiple_passes() {
        let ctx = eframe::egui::Context::default();
        let mut app = crate::app::PgxApp::new_with_ctx(&ctx);
        let mut raw = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1360.0, 860.0),
            )),
            ..Default::default()
        };
        for pass in 0..4 {
            raw.time = Some(pass as f64);
            let mut out = ctx.run_ui(raw.clone(), |ui| app.render_ui(ui));
            assert!(!out.shapes.is_empty(), "pass {pass} produced no shapes");
            out.textures_delta.clear();
        }
    }
}
