#![forbid(unsafe_code)]
//! SigmaOS-repository-signing — APT repo metadata signing CLI.
//!
//! Commands:
//!   keygen <name> <email>      — generate a signing key (batch, no passphrase)
//!   keys [--secret]            — list keys (fingerprint + uid)
//!   sign <Release-file> <key>  — produce InRelease + Release.gpg beside it
//!   verify <dir>               — verify InRelease and Release.gpg in dir
//!   verify-file <sig> [data]   — verify an arbitrary signature

use std::path::Path;
use std::process::ExitCode;

use repository_signing::{
    generate_key, list_keys, sign_release, verify_file, verify_inrelease, verify_release_gpg,
};

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sigmaos-repo-sign: {msg}");
    ExitCode::FAILURE
}

const USAGE: &str = "usage: sigmaos-repo-sign <command>\n\
         \n\
         commands:\n\
         \x20 keygen <name> <email>\n\
         \x20 keys [--secret]\n\
         \x20 sign <Release-file> <key-id-or-uid>\n\
         \x20 verify <repo-dir>\n\
         \x20 verify-file <signature> [signed-data]";

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2);
}

fn help() -> ! {
    println!("{USAGE}");
    std::process::exit(0);
}

fn show_verification(label: &str, v: &repository_signing::Verification) -> bool {
    if v.good {
        println!("{label}: GOOD {}", v.key.as_deref().unwrap_or(""));
        true
    } else {
        println!("{label}: BAD/UNTRUSTED");
        println!("{}", v.summary);
        false
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        help();
    }
    let Some((cmd, rest)) = args.split_first() else {
        usage();
    };
    match cmd.as_str() {
        "keygen" => {
            let (Some(name), Some(email)) = (rest.first(), rest.get(1)) else {
                return fail("usage: keygen <name> <email>");
            };
            match generate_key(name, email) {
                Ok(fpr) if !fpr.is_empty() => {
                    println!("key generated: {fpr}");
                    ExitCode::SUCCESS
                }
                Ok(_) => fail("key generated but fingerprint not found"),
                Err(e) => fail(e),
            }
        }
        "keys" => {
            let secret = rest.iter().any(|a| a == "--secret");
            match list_keys(secret) {
                Ok(keys) => {
                    for (fpr, uid) in &keys {
                        println!("{fpr}  {uid}");
                    }
                    if keys.is_empty() {
                        println!("no keys");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "sign" => {
            let (Some(release), Some(key)) = (rest.first(), rest.get(1)) else {
                return fail("usage: sign <Release-file> <key>");
            };
            match sign_release(Path::new(release), key) {
                Ok(()) => {
                    let dir = Path::new(release).parent().unwrap_or(Path::new("."));
                    println!("signed: {}", dir.join("InRelease").display());
                    println!("signed: {}", dir.join("Release.gpg").display());
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        "verify" => {
            let Some(dir) = rest.first() else {
                return fail("usage: verify <repo-dir>");
            };
            let dir = Path::new(dir);
            let mut ok = true;
            match verify_inrelease(dir) {
                Ok(v) => ok &= show_verification("InRelease", &v),
                Err(e) => {
                    println!("InRelease: {e}");
                    ok = false;
                }
            }
            match verify_release_gpg(dir) {
                Ok(v) => ok &= show_verification("Release.gpg", &v),
                Err(e) => {
                    println!("Release.gpg: {e}");
                    ok = false;
                }
            }
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "verify-file" => {
            let Some(sig) = rest.first() else {
                return fail("usage: verify-file <signature> [signed-data]");
            };
            let extra: Vec<String> = rest.get(1).map(|d| vec![d.clone()]).unwrap_or_default();
            match verify_file(Path::new(sig), &extra) {
                Ok(v) => {
                    if show_verification(sig, &v) {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    }
                }
                Err(e) => fail(e),
            }
        }
        _ => usage(),
    }
}
