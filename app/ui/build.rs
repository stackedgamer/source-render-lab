// Compiles the window's Slint files into Rust (src/lib.rs includes it).
fn main() {
    slint_build::compile("app.slint").expect("Slint UI failed to compile");
}
