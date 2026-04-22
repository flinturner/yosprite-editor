fn main() {
    // Only compile Windows resources when actually targeting Windows.
    // #[cfg(windows)] checks the *host* OS, but we need to check the *target*.
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") {
        #[cfg(windows)]
        {
            let mut res = winres::WindowsResource::new();
            res.set_icon("assets/app_icon.ico");
            res.compile().expect("Failed to compile Windows resources");
        }
    }
}
