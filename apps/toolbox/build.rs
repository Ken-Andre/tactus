fn main() {
    slint_build::compile("ui/toolbox.slint").expect("compile toolbox.slint");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets-bundled/icons/app_toolbox.ico");
        res.set("ProductName", "Tactus Toolbox");
        res.set("FileDescription", "Tactus Toolbox — Lanceur audio natif");
        res.compile().expect("embed toolbox icon");
    }
}
