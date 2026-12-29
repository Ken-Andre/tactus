fn main() {
    slint_build::compile("ui/outils.slint").expect("compile outils.slint");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets-bundled/icons/app_outils.ico");
        res.set("ProductName", "Tactus Outils");
        res.set("FileDescription", "Tactus Outils — Voix, séparation, pratique et mesure");
        res.compile().expect("embed outils icon");
    }
}
