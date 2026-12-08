fn main() {
    // Element debug info lets headless tests find buttons by accessible label.
    // Release builds leave it out to keep the binary small.
    let release = std::env::var("PROFILE").is_ok_and(|p| p == "release");
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into()).with_debug_info(!release);
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint UI must compile");
}
