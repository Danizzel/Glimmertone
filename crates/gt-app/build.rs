//! Gibt der Programmdatei Symbol, Namen und Version. `docs/logo/logo.py` erzeugt das Symbol.

fn main() {
    println!("cargo:rerun-if-changed=glimmertone.ico");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("glimmertone.ico")
        .set("ProductName", "Glimmertone")
        .set("FileDescription", "Glimmertone");
    resource.compile().expect("Symbol und Version ließen sich nicht einbinden");
}
