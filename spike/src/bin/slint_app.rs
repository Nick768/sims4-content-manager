slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()?;

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_default();
    let assets = exe_dir.join("assets");

    let titles = [
        "Weihnachtshaus am See", "Winterwunderland Café", "Gemütliches Blockhaus",
        "Schneemann-Familie", "Adventmarkt", "Zuckerstangen-Platz",
    ];
    let authors = ["Mikemont2", "BunnyKarli", "SimsLena", "OmaInge", "WinterFan", "Keksbäcker"];
    let mut cards = Vec::new();
    for i in 0..50usize {
        let img = slint::Image::load_from_path(&assets.join(format!("img{}.png", i % 5))).unwrap();
        cards.push(Card {
            title: format!("{} {}", titles[i % titles.len()], i + 1).into(),
            author: format!("von {}", authors[i % authors.len()]).into(),
            img,
        });
    }

    let window = MainWindow::new()?;
    window.set_cards(slint::ModelRc::new(slint::VecModel::from(cards)));
    window.run()
}
