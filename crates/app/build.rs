// Comprime la ayuda y mete el icono de Forja en el .exe (lo usan el Explorador, la barra de tareas y los accesos directos).
fn main() {
    println!("cargo:rerun-if-changed=forja.rc");
    println!("cargo:rerun-if-changed=assets/forja.ico");
    // La ayuda (F1) va comprimida dentro del exe.
    println!("cargo:rerun-if-changed=assets/ayuda.md");
    let md = std::fs::read("assets/ayuda.md").unwrap();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("ayuda.md.z");
    std::fs::write(out, miniz_oxide::deflate::compress_to_vec(&md, 10)).unwrap();
    embed_resource::compile("forja.rc", embed_resource::NONE).manifest_optional().unwrap();
}
