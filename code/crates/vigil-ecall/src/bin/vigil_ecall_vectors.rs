//! Write or check the test vectors the CC1312R firmware shares with vigil-ecall.
//!
//! usage: vigil_ecall_vectors --out DIR      write DIR/{frames,pendant,modem,radio}.txt
//!        vigil_ecall_vectors --check DIR    exit 1 if any file differs from the Rust code
//!
//! DIR is code/firmware/ecall/vectors. See vigil_ecall::vectors.

use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (mode, dir) = match args.as_slice() {
        [_, m, d] if m == "--out" || m == "--check" => (m.as_str(), Path::new(d)),
        _ => {
            eprintln!("usage: vigil_ecall_vectors --out DIR | --check DIR");
            std::process::exit(2)
        }
    };
    let mut ok = true;
    for (name, text) in vigil_ecall::vectors::all() {
        let path = dir.join(name);
        if mode == "--out" {
            std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
            std::fs::write(&path, &text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            println!("wrote {} ({} lines)", path.display(), text.lines().count());
        } else {
            let same = std::fs::read_to_string(&path).map(|have| have == text).unwrap_or(false);
            println!("{} {}", if same { "ok     " } else { "DIFFERS" }, path.display());
            ok &= same;
        }
    }
    if mode == "--check" {
        println!("check: {}", if ok { "OK" } else { "FAIL" });
        std::process::exit(if ok { 0 } else { 1 });
    }
}
