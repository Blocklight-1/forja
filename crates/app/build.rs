// Mete el icono de Forja en el .exe (lo usan el Explorador, la barra de tareas y los accesos directos).
fn main() {
    println!("cargo:rerun-if-changed=forja.rc");
    println!("cargo:rerun-if-changed=assets/forja.ico");
    embed_resource::compile("forja.rc", embed_resource::NONE).manifest_optional().unwrap();
}
