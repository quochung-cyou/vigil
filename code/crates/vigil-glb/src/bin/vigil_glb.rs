//! Inspect the asset pipeline's packed GLBs.
//!
//!   vigil_glb decode <packed.glb> <plain.glb>   write the plain equivalent (vigil_glb::decode)
//!   vigil_glb info <file.glb>                    extensions, meshes, accessors, bytes
//!   vigil_glb --check <file.glb>...              each file decodes

use std::path::Path;

fn read(p: &str) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("{p}: {e}"))
}

fn info(p: &str) -> Result<(), String> {
    let bytes = read(p)?;
    let g = vigil_glb::Glb::parse(&bytes).map_err(|e| format!("{p}: {e}"))?;
    let plain = vigil_glb::Glb::parse(&vigil_glb::decode(&bytes).map_err(|e| format!("{p}: {e}"))?).map_err(|e| e.to_string())?;
    println!("{p}: {} bytes ({} binary, {} decoded)", bytes.len(), g.bin.len(), plain.bin.len());
    println!("  extensions used: {}", g.json["extensionsUsed"]);
    for (i, m) in g.json["meshes"].as_array().into_iter().flatten().enumerate() {
        let prims = m["primitives"].as_array().map_or(0, Vec::len);
        println!("  mesh {i} {:?}: {prims} primitive(s)", m["name"].as_str().unwrap_or(""));
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["decode", src, dst] => read(src).and_then(|b| {
            let out = vigil_glb::decode(&b).map_err(|e| format!("{src}: {e}"))?;
            std::fs::write(Path::new(dst), out).map_err(|e| format!("{dst}: {e}"))
        }),
        ["info", file] => info(file),
        ["--check", files @ ..] if !files.is_empty() => files.iter().try_for_each(|f| {
            read(f).and_then(|b| vigil_glb::decode(&b).map(|_| ()).map_err(|e| format!("{f}: {e}")))
        }),
        _ => Err("usage: vigil_glb decode <packed.glb> <plain.glb> | info <file.glb> | --check <file.glb>...".into()),
    };
    if let Err(e) = r {
        eprintln!("vigil_glb: {e}");
        std::process::exit(1);
    }
}
