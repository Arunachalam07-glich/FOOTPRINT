fn main() {
    println!("cargo:rerun-if-changed=ui/app.slint");
    println!("cargo:rerun-if-changed=src/theme.rs");
    slint_build::compile("ui/app.slint").expect("failed to compile Slint UI");
}
