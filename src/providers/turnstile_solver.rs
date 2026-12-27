//! Sub2API password login only. This is not a solving service for other sites.
//!
//! Pinned solver: <https://github.com/proofofbots/cloudflare-challenge-solver>
//! commit `84219bf8d694798de6c668184b69a22099e5557a`.
//! That repository publishes no license, so this tree does not vendor its source.
//! The operator builds `cf-solve` from that commit and points
//! `ZAKO_PROVIDER_TURNSTILE_SOLVER` at `scripts/provider-turnstile-solver.sh`.
//! The child receives the panel URL and the public site key, never a password,
//! cookie, or clearance value. Child stderr is discarded.

use std::{collections::HashMap, process::Stdio, time::Duration};

use tokio::{io::AsyncReadExt, process::Command, time::timeout};

pub const CF_SOLVER_COMMIT: &str = "84219bf8d694798de6c668184b69a22099e5557a";

const MAX_OUTPUT: usize = 8192;

#[derive(Clone)]
pub struct ProviderSolverSettings {
    pub command: Option<String>,
    pub cf_solve_bin: Option<String>,
    pub cf_solve_src: Option<String>,
    /// Test-only path. Not read from the environment or `.env`.
    pub argv_record: Option<String>,
    pub headless: bool,
}

pub(super) struct Solved {
    pub token: Option<String>,
    pub cookie: Option<String>,
}

#[derive(Debug)]
pub(super) enum SolverFail {
    BadOutput,
    Failed,
}

pub fn solver_settings_from_env(env_values: &HashMap<String, String>) -> ProviderSolverSettings {
    ProviderSolverSettings {
        command: env_setting(env_values, "ZAKO_PROVIDER_TURNSTILE_SOLVER"),
        cf_solve_bin: env_setting(env_values, "ZAKO_CF_SOLVE_BIN"),
        cf_solve_src: env_setting(env_values, "ZAKO_CF_SOLVE_SRC"),
        argv_record: None,
        headless: display_absent(),
    }
}

fn display_absent() -> bool {
    !matches!(std::env::var("DISPLAY"), Ok(value) if !value.trim().is_empty())
}

fn env_setting(env_values: &HashMap<String, String>, key: &str) -> Option<String> {
    let raw = std::env::var(key)
        .ok()
        .or_else(|| env_values.get(key).cloned())?;
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 4096 || raw.chars().any(|c| c.is_control()) {
        None
    } else {
        Some(raw.to_owned())
    }
}

pub(super) fn parse_output(bytes: &[u8]) -> Result<Solved, SolverFail> {
    if bytes.len() > MAX_OUTPUT || bytes.contains(&0) {
        return Err(SolverFail::BadOutput);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| SolverFail::BadOutput)?;
    let mut token = None;
    let mut cookie = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(value) = line.strip_prefix("TOKEN ") {
            if token.is_some() || !valid_token(value) {
                return Err(SolverFail::BadOutput);
            }
            token = Some(value.to_owned());
        } else if let Some(value) = line.strip_prefix("COOKIE ") {
            if cookie.is_some() || !valid_cookie(value) {
                return Err(SolverFail::BadOutput);
            }
            cookie = Some(value.to_owned());
        } else {
            return Err(SolverFail::BadOutput);
        }
    }
    if token.is_none() && cookie.is_none() {
        return Err(SolverFail::BadOutput);
    }
    Ok(Solved { token, cookie })
}

fn valid_token(value: &str) -> bool {
    (8..=2048).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn valid_cookie(value: &str) -> bool {
    (1..=4096).contains(&value.len())
        && value.as_bytes().contains(&b'=')
        && value.bytes().all(|b| (0x20..0x7f).contains(&b))
}

pub(super) fn valid_site_key(value: &str) -> bool {
    (8..=200).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub(super) async fn solve(
    settings: &ProviderSolverSettings,
    page_url: &str,
    site_key: &str,
) -> Result<Solved, SolverFail> {
    let Some(command) = settings.command.as_deref() else {
        return Err(SolverFail::Failed);
    };
    if !page_url.starts_with("http://") && !page_url.starts_with("https://") {
        return Err(SolverFail::Failed);
    }
    if !valid_site_key(site_key) || !std::path::Path::new(command).is_file() {
        return Err(SolverFail::Failed);
    }
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    if path.chars().any(|c| c.is_control()) {
        return Err(SolverFail::Failed);
    }
    let mut command = Command::new(command);
    command
        .args([
            "--url",
            page_url,
            "--site-key",
            site_key,
            "--commit",
            CF_SOLVER_COMMIT,
        ])
        .env_clear()
        .env("PATH", path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(bin) = settings
        .cf_solve_bin
        .as_deref()
        .filter(|value| !value.chars().any(|c| c.is_control()))
    {
        command.env("ZAKO_CF_SOLVE_BIN", bin);
    }
    if let Some(src) = settings
        .cf_solve_src
        .as_deref()
        .filter(|value| !value.chars().any(|c| c.is_control()))
    {
        command.env("ZAKO_CF_SOLVE_SRC", src);
    }
    if let Some(record) = settings
        .argv_record
        .as_deref()
        .filter(|value| !value.chars().any(|c| c.is_control()))
    {
        command.env("ZAKO_SOLVER_ARGV_RECORD", record);
    }
    let mut child = command.spawn().map_err(|_| SolverFail::Failed)?;
    let mut stdout = child.stdout.take().ok_or(SolverFail::Failed)?;
    let read = async {
        let mut buf = Vec::new();
        let mut chunk = [0_u8; 1024];
        loop {
            if buf.len() > MAX_OUTPUT {
                break;
            }
            let read = stdout.read(&mut chunk).await.map_err(|_| ())?;
            if read == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..read]);
        }
        Ok::<Vec<u8>, ()>(buf)
    };
    let output = match timeout(Duration::from_secs(25), read).await {
        Ok(Ok(output)) => output,
        _ => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(SolverFail::Failed);
        }
    };
    let status = timeout(Duration::from_secs(5), child.wait())
        .await
        .map_err(|_| SolverFail::Failed)?
        .map_err(|_| SolverFail::Failed)?;
    if output.len() > MAX_OUTPUT {
        let _ = child.kill().await;
        let _ = child.wait().await;
        return Err(SolverFail::Failed);
    }
    if !status.success() {
        return Err(SolverFail::Failed);
    }
    parse_output(&output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_accepts_a_token_and_rejects_clearance_as_a_token() {
        let solved = parse_output(b"TOKEN mock-turnstile-proof-never-persist\n").unwrap();
        assert_eq!(
            solved.token.as_deref(),
            Some("mock-turnstile-proof-never-persist")
        );
        assert!(solved.cookie.is_none());

        let cookie_only =
            parse_output(b"COOKIE cf_clearance=secret-clearance-value-not-a-token\n").unwrap();
        assert!(cookie_only.token.is_none());
        assert!(cookie_only.cookie.is_some());

        assert!(parse_output(b"TOKEN cf_clearance=secret\n").is_err());
        assert!(parse_output(b"cf_clearance=secret-clearance-value\n").is_err());
        assert!(parse_output(b"TOKEN short\n").is_err());
        assert!(parse_output(b"").is_err());
    }
}
