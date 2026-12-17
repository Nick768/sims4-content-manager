use eframe::egui;
use std::time::Instant;

struct App {
    textures: Vec<egui::TextureHandle>,
    start: Instant,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_default();
        let mut textures = Vec::new();
        for i in 0..5 {
            let path = exe_dir.join("assets").join(format!("img{i}.png"));
            let img = image::open(&path).expect("img").to_rgba8();
            let (w, h) = img.dimensions();
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [w as usize, h as usize],
                img.as_raw(),
            );
            textures.push(cc.egui_ctx.load_texture(
                format!("img{i}"),
                color,
                egui::TextureOptions::LINEAR,
            ));
        }
        Self { textures, start: Instant::now() }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let titles = [
            "Weihnachtshaus am See", "Winterwunderland Café", "Gemütliches Blockhaus",
            "Schneemann-Familie", "Adventmarkt", "Zuckerstangen-Platz",
        ];
        let authors = ["Mikemont2", "BunnyKarli", "SimsLena", "OmaInge", "WinterFan", "Keksbäcker"];
        {
            ui.horizontal(|ui| {
                ui.heading(egui::RichText::new("Sims 4 Sachen").size(30.0));
                ui.add_space(12.0);
                ui.add_sized([120.0, 48.0], egui::Button::new("Galerie"));
                ui.add_sized([140.0, 48.0], egui::Button::new("Meine Sachen"));
                ui.add_sized([100.0, 48.0], egui::Button::new("Store"));
                ui.label(egui::RichText::new(format!("FPS {:.0}", 1.0 / ui.ctx().input(|i| i.unstable_dt).max(0.001))).small());
            });
            ui.add_space(12.0);
            ui.label(egui::RichText::new("Was möchtest du finden?").size(20.0));
            ui.add_space(8.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                for i in 0..50usize {
                    let tex = &self.textures[i % 5];
                    egui::Frame::new()
                        .fill(egui::Color32::WHITE)
                        .corner_radius(10.0)
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(egui::Image::new((tex.id(), egui::vec2(210.0, 134.0))));
                                ui.add_space(14.0);
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new(format!("{} {}", titles[i % titles.len()], i + 1)).size(22.0).strong());
                                    ui.label(egui::RichText::new(format!("von {}", authors[i % authors.len()])).size(17.0));
                                    ui.add_space(40.0);
                                    ui.add_sized([140.0, 44.0], egui::Button::new("Laden"));
                                });
                            });
                        });
                    ui.add_space(8.0);
                }
            });
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1100.0, 760.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Sims 4 Sachen – egui (glow) Spike",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
