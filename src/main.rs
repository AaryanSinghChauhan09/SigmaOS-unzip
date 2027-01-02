#![forbid(unsafe_code)]

//! sigmaos-unzip — unzip(1)-compatible CLI.

use sigmaos_unzip::{extract, list_entries, ComponentError, UnzipOptions};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "unzip [OPTIONS] FILE [MEMBERS...]
Extract ZIP archives.

Options:
  -l            list archive contents
  -t            test archive integrity
  -o            overwrite files without prompting
  -q            quiet
  -d DIR        extract into DIR
  -h, --help    show this help
  -V, --version show version
";

fn main() -> ExitCode {
    let mut opts = UnzipOptions::default();
    let mut list = false;
    let mut pos: Vec<String> = Vec::new();
    let mut it = env::args().skip(1).peekable();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-l" => list = true,
            "-t" => opts.test = true,
            "-o" => opts.overwrite = true,
            "-q" => opts.quiet = true,
            "-d" => {
                opts.dest = it.next().map(PathBuf::from);
            }
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("unzip 0.1.0 (SigmaOS)");
                return ExitCode::SUCCESS;
            }
            _ if a.starts_with('-') && a.len() > 1 => {
                // combined short flags
                let mut ok = true;
                for c in a[1..].chars() {
                    match c {
                        'l' => list = true,
                        't' => opts.test = true,
                        'o' => opts.overwrite = true,
                        'q' => opts.quiet = true,
                        _ => ok = false,
                    }
                }
                if !ok {
                    eprintln!("unzip: invalid option: {a}");
                    return ExitCode::from(1);
                }
            }
            _ => pos.push(a),
        }
    }
    if pos.is_empty() {
        eprint!("{USAGE}");
        return ExitCode::from(1);
    }
    let file = &pos[0];
    opts.members = pos[1..].to_vec();
    let data = match fs::read(file) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("unzip: cannot open {file}: {e}");
            return ExitCode::from(1);
        }
    };
    let result = if list {
        match list_entries(&data) {
            Ok(lines) => {
                println!("Archive:  {file}");
                for l in lines {
                    println!("{l}");
                }
                Ok((0, 0))
            }
            Err(e) => Err(e),
        }
    } else {
        extract(&data, &opts)
    };
    match result {
        Ok((done, skipped)) => {
            if !opts.quiet {
                if opts.test {
                    println!("{done} files tested OK");
                } else {
                    println!("{done} files extracted, {skipped} skipped");
                }
            }
            ExitCode::SUCCESS
        }
        Err(ComponentError::Io(e)) => {
            eprintln!("unzip: {e}");
            ExitCode::from(1)
        }
        Err(e) => {
            eprintln!("unzip: {file}: {e}");
            ExitCode::from(1)
        }
    }
}
