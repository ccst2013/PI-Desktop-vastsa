//! One-use initial SSH password delivery. Never handles MFA or bastion assets.
use super::types::{Result, TerminalError};
use portable_pty::CommandBuilder;

#[cfg(unix)]
const ASKPASS: &str = r#"#!/bin/sh
if [ "${SSH_ASKPASS_PROMPT-}" = confirm ]; then
  printf '%s ' "$1" >/dev/tty || exit 1
  IFS= read -r answer </dev/tty || exit 1
  printf '%s\n' "$answer"
  exit 0
fi
case "${1-}" in
  "$AIE_SSH_PASSWORD_TARGET's password:"|"$AIE_SSH_PASSWORD_TARGET's password: ") ;;
  *) exit 1 ;;
esac
# Atomic consumption: later prompts cannot reuse the saved password.
mv "$AIE_SSH_PASSWORD_FILE" "$AIE_SSH_PASSWORD_FILE.used" 2>/dev/null || exit 1
trap 'rm -f "$AIE_SSH_PASSWORD_FILE.used"' EXIT HUP INT TERM
cat "$AIE_SSH_PASSWORD_FILE.used"
"#;

pub struct InitialPassword {
    _directory: tempfile::TempDir,
}

impl InitialPassword {
    #[cfg(unix)]
    pub fn prepare(command: &mut CommandBuilder, password: &str, target: &str) -> Result<Self> {
        use std::{
            fs::{self, OpenOptions},
            io::Write,
            os::unix::fs::{OpenOptionsExt, PermissionsExt},
        };
        let directory = tempfile::Builder::new()
            .prefix("aie-ssh-auth-")
            .tempdir()
            .map_err(|_| {
                TerminalError::new(
                    "TERMINAL_CREDENTIAL_FAILED",
                    "Unable to prepare SSH authentication",
                )
            })?;
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).map_err(|_| {
            TerminalError::new(
                "TERMINAL_CREDENTIAL_FAILED",
                "Unable to restrict SSH authentication files",
            )
        })?;
        let secret = directory.path().join("password");
        let helper = directory.path().join("askpass");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&secret)
            .map_err(|_| {
                TerminalError::new(
                    "TERMINAL_CREDENTIAL_FAILED",
                    "Unable to prepare SSH password",
                )
            })?;
        file.write_all(password.as_bytes())
            .and_then(|_| file.write_all(b"\n"))
            .map_err(|_| {
                TerminalError::new(
                    "TERMINAL_CREDENTIAL_FAILED",
                    "Unable to prepare SSH password",
                )
            })?;
        fs::write(&helper, ASKPASS)
            .and_then(|_| fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)))
            .map_err(|_| {
                TerminalError::new(
                    "TERMINAL_CREDENTIAL_FAILED",
                    "Unable to prepare SSH askpass",
                )
            })?;
        command.env("SSH_ASKPASS", helper);
        command.env("SSH_ASKPASS_REQUIRE", "force");
        command.env("DISPLAY", "aie-local-askpass");
        command.env("AIE_SSH_PASSWORD_FILE", secret);
        command.env("AIE_SSH_PASSWORD_TARGET", target);
        Ok(Self {
            _directory: directory,
        })
    }

    #[cfg(not(unix))]
    pub fn prepare(_: &mut CommandBuilder, _: &str, _: &str) -> Result<Self> {
        Err(TerminalError::new(
            "TERMINAL_CREDENTIAL_UNSUPPORTED",
            "Saved SSH passwords are unavailable on this platform; use manual authentication",
        ))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{os::unix::fs::PermissionsExt, process::Command};

    #[test]
    fn password_is_one_use_restricted_and_not_an_argv_or_environment_value() {
        let mut builder = CommandBuilder::new("ssh");
        let auth =
            InitialPassword::prepare(&mut builder, "fixture secret", "user@fixture").unwrap();
        let directory = auth._directory.path();
        assert_eq!(
            std::fs::metadata(directory).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let helper = directory.join("askpass");
        let secret = directory.join("password");
        assert_eq!(
            std::fs::metadata(&secret).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let ask = |prompt: &str| {
            Command::new(&helper)
                .arg(prompt)
                .env("AIE_SSH_PASSWORD_FILE", &secret)
                .env("AIE_SSH_PASSWORD_TARGET", "user@fixture")
                .output()
                .unwrap()
        };
        assert!(!ask("Verification code:").status.success());
        assert!(!ask("user@other-target's password: ").status.success());
        assert!(secret.exists());
        let response = ask("user@fixture's password: ");
        assert!(response.status.success());
        assert_eq!(response.stdout, b"fixture secret\n");
        assert!(!ask("user@fixture's password: ").status.success());
        let path = directory.to_owned();
        drop(auth);
        assert!(!path.exists());
    }
}
