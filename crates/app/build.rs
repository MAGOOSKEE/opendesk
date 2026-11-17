use std::fmt::Write as _;
use std::path::Path;

fn main() {
    let cfg = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/main.slint", cfg).unwrap();

    // Embed every Material icon into the binary: a table of (name, svg bytes).
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/material");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".svg")).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut code = String::from("pub static ICON_DATA: &[(&str, &[u8])] = &[\n");
    for n in &names {
        // A plain joined path: canonicalize would turn a network drive into a UNC path rustc cannot read.
        let p = dir.join(format!("{n}.svg")).display().to_string().replace('\\', "/");
        let _ = writeln!(code, "    ({n:?}, include_bytes!({p:?})),");
    }
    code.push_str("];\n");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("icon_table.rs");
    std::fs::write(out, code).unwrap();

    // Embed the app icon in the Windows executable.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=app.rc");
        println!("cargo:rerun-if-changed=../../assets/opendesk.ico");
        let _ = embed_resource::compile("app.rc", embed_resource::NONE);
    }
}
