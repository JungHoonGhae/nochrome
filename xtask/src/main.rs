//! Workspace automation runner stub.
//!
//! Full verification (`verify`), notice generation (`notices`), font fetching
//! (`fetch-fonts`), and benchmarking (`bench`) commands will be implemented in Slice 2 (#14).

use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut out = io::stdout().lock();
    let mut err = io::stderr().lock();

    match args.next().as_deref() {
        None | Some("-h" | "--help" | "help") => {
            let _ = writeln!(
                out,
                "nochrome xtask stub (Slice 2 #14 will implement: verify, notices, fetch-fonts, bench)"
            );
            ExitCode::SUCCESS
        }
        Some(cmd @ ("verify" | "notices" | "fetch-fonts" | "bench")) => {
            let _ = writeln!(
                out,
                "xtask `{cmd}` is a Slice 1 stub; full implementation arrives in Slice 2 (#14)."
            );
            ExitCode::SUCCESS
        }
        Some(unknown) => {
            let _ = writeln!(
                err,
                "unknown xtask command `{unknown}`; expected one of: verify, notices, fetch-fonts, bench"
            );
            ExitCode::from(2)
        }
    }
}
