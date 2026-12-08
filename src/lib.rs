#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-repository-signing: APT repository metadata signing.
//!
//! Real implementation over GnuPG: produces `InRelease` (clearsigned
//! `Release`) and `Release.gpg` (detached armored signature), verifies
//! both forms, and lists secret/public keys. Mirrors the Debian archive
//! signing workflow (`apt-secure`).
//!
//! Binary is `SIGMAOS_GPG` or `gpg`; keyring via `GNUPGHOME`.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

/// A verified signature result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verification {
    /// `Good` when gpg reported a good signature.
    pub good: bool,
    /// Signing key fingerprint/id when parsed.
    pub key: Option<String>,
    /// gpg's status output summary.
    pub summary: String,
}

fn gpg_bin() -> String {
    std::env::var("SIGMAOS_GPG")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "gpg".to_string())
}

fn run_gpg(args: &[String]) -> io::Result<std::process::Output> {
    Command::new(gpg_bin())
        .args(args)
        .stdin(Stdio::null())
        .output()
}

/// Validate a key spec: fingerprint hex (>= 8 chars) or anything gpg
/// accepts as `--local-user` (we only reject empty/control chars).
pub fn valid_key_spec(key: &str) -> bool {
    !key.is_empty() && key.len() <= 256 && !key.chars().any(|c| c.is_control())
}

/// Sign `release_path` producing `InRelease` and `Release.gpg` next to
/// it (the Debian apt-secure layout).
pub fn sign_release(release: &Path, key: &str) -> io::Result<()> {
    if !valid_key_spec(key) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid signing key spec",
        ));
    }
    if !release.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{}: no such file", release.display()),
        ));
    }
    let dir = release.parent().unwrap_or(Path::new("."));
    let inrelease = dir.join("InRelease");
    let release_gpg = dir.join("Release.gpg");

    // InRelease: clearsigned copy of Release.
    let out = run_gpg(&[
        "--yes".into(),
        "--batch".into(),
        "--pinentry-mode".into(),
        "loopback".into(),
        format!("--local-user={key}"),
        "--output".into(),
        inrelease.display().to_string(),
        "--clearsign".into(),
        release.display().to_string(),
    ])?;
    if !out.status.success() {
        return Err(gpg_err("clearsign", &out));
    }
    // Release.gpg: detached armored signature over Release.
    let out = run_gpg(&[
        "--yes".into(),
        "--batch".into(),
        "--pinentry-mode".into(),
        "loopback".into(),
        format!("--local-user={key}"),
        "--output".into(),
        release_gpg.display().to_string(),
        "--detach-sign".into(),
        "--armor".into(),
        release.display().to_string(),
    ])?;
    if !out.status.success() {
        return Err(gpg_err("detach-sign", &out));
    }
    Ok(())
}

fn gpg_err(op: &str, out: &std::process::Output) -> io::Error {
    io::Error::other(format!(
        "gpg {op} failed ({}): {}",
        out.status,
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

/// Verify `InRelease` (clearsigned) in `dir`.
pub fn verify_inrelease(dir: &Path) -> io::Result<Verification> {
    verify_file(&dir.join("InRelease"), &[])
}

/// Verify `Release.gpg` against `Release` in `dir`.
pub fn verify_release_gpg(dir: &Path) -> io::Result<Verification> {
    verify_file(
        &dir.join("Release.gpg"),
        &[dir.join("Release").display().to_string()],
    )
}

/// Verify a signature file. `extra` are additional args (e.g. the signed
/// data file for detached sigs).
pub fn verify_file(sig: &Path, extra: &[String]) -> io::Result<Verification> {
    if !sig.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{}: no such file", sig.display()),
        ));
    }
    // gpg --verify expects signature first, then signed data.
    let mut args = vec![
        "--verify".to_string(),
        "--status-fd".to_string(),
        "1".to_string(),
        "--logger-fd".to_string(),
        "2".to_string(),
        sig.display().to_string(),
    ];
    args.extend(extra.iter().cloned());
    let out = run_gpg(&args)?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let good = stdout.contains("[GNUPG:] VALIDSIG") || stderr.contains("Good signature");
    let key = stdout
        .lines()
        .find_map(|l| {
            l.strip_prefix("[GNUPG:] VALIDSIG ")
                .map(|r| r.split_whitespace().next().unwrap_or("").to_string())
        })
        .filter(|s| !s.is_empty());
    Ok(Verification {
        good,
        key,
        summary: format!("{}{}", stdout.trim(), stderr.trim()),
    })
}

/// List keys: returns `(fingerprint, uid)` pairs from
/// `gpg --list-keys --with-colons`.
pub fn list_keys(secret: bool) -> io::Result<Vec<(String, String)>> {
    let mut args = vec!["--list-keys".to_string(), "--with-colons".to_string()];
    if secret {
        args = vec![
            "--list-secret-keys".to_string(),
            "--with-colons".to_string(),
        ];
    }
    let out = run_gpg(&args)?;
    if !out.status.success() {
        return Ok(Vec::new());
    }
    // fpr lines give fingerprint; following uid line gives identity.
    let text = String::from_utf8_lossy(&out.stdout);
    let mut keys = Vec::new();
    let mut cur_fpr: Option<String> = None;
    for line in text.lines() {
        let f: Vec<&str> = line.split(':').collect();
        match f.first().copied() {
            Some("fpr") if f.len() > 9 => {
                cur_fpr = Some(f[9].to_string());
            }
            Some("uid") if f.len() > 9 => {
                if let Some(fp) = cur_fpr.take() {
                    keys.push((fp, f[9].to_string()));
                }
            }
            _ => {}
        }
    }
    Ok(keys)
}

/// Generate a quick test signing key (batch mode, no passphrase).
/// Used by `keygen` CLI and tests. Returns fingerprint.
pub fn generate_key(name: &str, email: &str) -> io::Result<String> {
    let batch = format!(
        "Key-Type: RSA\nKey-Length: 2048\nName-Real: {name}\nName-Email: {email}\nExpire-Date: 0\n%no-protection\n%commit\n"
    );
    let mut child = Command::new(gpg_bin())
        .args(["--batch", "--pinentry-mode", "loopback", "--gen-key"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    use std::io::Write;
    child.stdin.as_mut().unwrap().write_all(batch.as_bytes())?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(gpg_err("gen-key", &out));
    }
    // Find the fingerprint via --with-colons list-secret-keys.
    let keys = list_keys(true)?;
    Ok(keys
        .iter()
        .find(|(_, uid)| uid.contains(email))
        .map(|(f, _)| f.clone())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_spec_validation() {
        assert!(valid_key_spec("A1B2C3D4"));
        assert!(valid_key_spec("test@example.com"));
        assert!(!valid_key_spec(""));
        assert!(!valid_key_spec("bad\nkey"));
    }

    #[test]
    fn sign_and_verify_roundtrip() {
        if Command::new(gpg_bin()).arg("--version").output().is_err() {
            eprintln!("gpg not available, skipping");
            return;
        }
        let dir = std::env::temp_dir().join(format!("siggpg-{}", std::process::id()));
        let gnupg = dir.join("gnupg");
        std::fs::create_dir_all(&gnupg).unwrap();
        std::env::set_var("GNUPGHOME", &gnupg);
        let email = format!("test-{}@example.com", std::process::id());
        let fpr = generate_key("SigmaOS Test", &email).expect("gen-key");
        assert!(!fpr.is_empty(), "no fingerprint returned");

        // Write a Release file and sign it.
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let release = repo.join("Release");
        std::fs::write(&release, "SHA256:\n abc123  Packages\n").unwrap();
        sign_release(&release, &fpr).unwrap();
        assert!(repo.join("InRelease").is_file());
        assert!(repo.join("Release.gpg").is_file());

        let v1 = verify_inrelease(&repo).unwrap();
        assert!(v1.good, "InRelease verify failed: {}", v1.summary);
        let v2 = verify_release_gpg(&repo).unwrap();
        assert!(v2.good, "Release.gpg verify failed: {}", v2.summary);

        std::env::remove_var("GNUPGHOME");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
