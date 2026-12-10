//! Reads a generated folder's manifest.json as the contract's readers do
//! (`vigil_contract::read_site_manifest`: every entry a `SiteFileEntry`), for
//! the tools that cannot call it: tools/fixtures/fixtures.py `add` runs it on
//! its `--run-manifest` before anything else.
//!
//!     vigil_manifest_check <manifest.json>
//!
//! Exit 0: it reads (the number of entries on stdout); 1: it does not (the
//! reader's message on stderr, naming the file); 2: usage.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path] = args.as_slice() else {
        eprintln!("usage: vigil_manifest_check <manifest.json>");
        return ExitCode::from(2);
    };
    let read = std::fs::read(path)
        .map_err(|e| format!("{path}: {e}"))
        .and_then(|bytes| vigil_contract::read_site_manifest(&bytes).map_err(|e| format!("{path}: {e}")));
    match read {
        Ok(entries) => {
            println!("{path}: {} entries, each a SiteFileEntry", entries.len());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
