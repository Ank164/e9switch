// Embed the E9 icon into every exe.
fn main() {
    println!("cargo:rerun-if-changed=assets/e9.rc");
    println!("cargo:rerun-if-changed=assets/e9.ico");
    let _ = embed_resource::compile("assets/e9.rc", embed_resource::NONE);
}
