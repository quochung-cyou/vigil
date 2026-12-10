//! Compare two home runs' written files.
//!
//!   vigil_run_diff A_DIR B_DIR [--site A_SITE B_SITE] [--resumed a|b] [--json OUT]
//!       A_DIR and B_DIR are run folders as `vigil_wing_record --out-dir`
//!       writes them, A_SITE and B_SITE their `--site-dir` folders. Compared:
//!       the file names, each file's bytes and every manifest entry; on a byte
//!       difference, every differing record of the file's streams (t,
//!       apartment, field, A, B), the counts per stream and the first
//!       divergence per apartment. Left out: the perception timing files
//!       (the host's wall clock) and their manifest entries, and with
//!       `--resumed` the resumed run's `resumedFrom` in its manifest entries,
//!       where it must be. Nothing else. The text lists the first differences;
//!       `--json OUT` writes every one.
//!   vigil_run_diff --check
//!       the comparison's own cases on synthetic run folders (written under
//!       TMPDIR and left there); builds no home
//!
//! Exits 0 if the runs are identical after what is left out, 1 on any
//! difference, 2 on a usage error or an unreadable input (vigil_wing::run_diff).

use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let (code, text) = vigil_wing::run_diff::cli(&argv);
    if code == 2 {
        eprint!("{text}");
    } else {
        print!("{text}");
    }
    ExitCode::from(code)
}
