use super::{
    process,
    session::{Handle, Session},
    types::*,
};
use std::time::Duration;

struct Fixture(Handle);
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Ok(mut terminal) = self.0.lock() {
            terminal.close();
        }
    }
}

async fn until(handle: &Handle, predicate: impl Fn(&Session) -> bool) {
    let notify = handle.lock().unwrap().changed.clone();
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let notified = notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if predicate(&handle.lock().unwrap()) {
                return;
            }
            notified.await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        let state = handle.lock().unwrap();
        let replay: Vec<u8> = state
            .replay
            .iter()
            .flat_map(|(_, bytes)| bytes.clone())
            .collect();
        panic!(
            "terminal did not settle: {:?}; output: {}",
            state.snapshot,
            String::from_utf8_lossy(&replay)
        );
    });
}

async fn run(handle: &Handle, text: &str) -> CommandResult {
    until(handle, |s| s.snapshot.phase == "ready").await;
    let id = uuid::Uuid::new_v4().to_string();
    {
        let mut s = handle.lock().unwrap();
        let stamp = s.snapshot.context.clone();
        s.reserve(&stamp, &id).unwrap();
        s.begin(&stamp, &id, text).unwrap();
    }
    until(handle, |s| s.active.as_ref().is_some_and(|a| a.ended)).await;
    handle.lock().unwrap().result().unwrap()
}

#[tokio::test]
async fn bash_current_state_and_nested_shell_return() {
    let home = tempfile::tempdir().unwrap();
    let fixture = Fixture(process::fixture("bash-test", "bash", home.path()).unwrap());
    until(&fixture.0, |s| s.snapshot.phase == "ready").await;
    fixture
        .0
        .lock()
        .unwrap()
        .user_input("export AIE_FIXTURE=shared; cd /tmp; fixture_fn() { printf function; }\r")
        .unwrap();
    until(&fixture.0, |s| s.snapshot.phase == "ready").await;
    let result = run(&fixture.0, "printf '%s:' \"$AIE_FIXTURE\"; pwd; fixture_fn").await;
    assert_eq!(result.exit_code, Some(0));
    assert!(result.output.contains("shared:/tmp"), "{}", result.output);
    assert!(result.output.contains("function"));
    let parent = fixture.0.lock().unwrap().snapshot.context.frame_id.clone();
    fixture.0.lock().unwrap().user_input("bash\r").unwrap();
    until(&fixture.0, |s| {
        s.snapshot.phase == "ready" && s.snapshot.frames.len() == 2
    })
    .await;
    let result = run(&fixture.0, "printf '%s' \"$AIE_FIXTURE\"").await;
    assert!(result.output.contains("shared"));
    fixture.0.lock().unwrap().user_input("exit\r").unwrap();
    until(&fixture.0, |s| {
        s.snapshot.phase == "ready" && s.snapshot.context.frame_id == parent
    })
    .await;
    assert_eq!(fixture.0.lock().unwrap().snapshot.frames.len(), 1);
}

#[tokio::test]
async fn zsh_current_state_and_multiline_commands() {
    let home = tempfile::tempdir().unwrap();
    let fixture = Fixture(process::fixture("zsh-test", "zsh", home.path()).unwrap());
    until(&fixture.0, |s| s.snapshot.phase == "ready").await;
    let result = run(
        &fixture.0,
        "export AIE_FIXTURE=zsh\ncd /tmp\nprintf '%s:%s' \"$AIE_FIXTURE\" \"$PWD\"",
    )
    .await;
    assert_eq!(result.exit_code, Some(0));
    assert!(result.output.contains("zsh:/tmp"), "{}", result.output);
    assert!(run(&fixture.0, "printf '%s' \"$AIE_FIXTURE\"")
        .await
        .output
        .contains("zsh"));
}

fn connection() -> Connection {
    Connection {
        version: 1,
        id: "test".into(),
        name: "test".into(),
        host: "test".into(),
        port: 22,
        user: String::new(),
        auth: "agent".into(),
        identity_file: None,
        login: "shell".into(),
        initial_directory: None,
        has_secret: false,
    }
}
fn record(id: &str, parent: &str, seq: u64, kind: &str, fields: &str) -> Vec<u8> {
    format!("\x1b]777;AIE;token;{id};{parent};{seq};{kind};{fields}\x07").into_bytes()
}
fn ready(id: &str, parent: &str, seq: u64) -> Vec<u8> {
    record(id, parent, seq, "ready", "686f7374;75736572;bash;2f")
}

#[test]
fn pending_user_line_and_menu_revoke_admission() {
    let mut s = Session::new("session", &connection(), "token".into(), 30, 120);
    s.writer = Some(Box::new(Vec::<u8>::new()));
    s.receive(&ready("a", "", 1));
    let old = s.snapshot.context.clone();
    s.reserve(&old, "call").unwrap();
    s.user_input("partial").unwrap();
    s.receive(&ready("a", "", 2));
    assert!(!s.reservation_current(&old, "call"));
    assert_ne!(s.snapshot.phase, "ready");
    s.receive(b"\x1b[2J\x1b[H[Search]\r\nNUM NAME IP:PORT PROTO USER GROUP\r\n");
    assert_eq!(s.snapshot.phase, "menu");
    assert!(s.snapshot.frames.is_empty());
    assert!(s.initialize(&s.snapshot.context.clone()).is_err());
}

#[test]
fn disconnect_never_preserves_execution_authority() {
    let mut s = Session::new("session", &connection(), "token".into(), 30, 120);
    s.writer = Some(Box::new(Vec::<u8>::new()));
    s.receive(&ready("a", "", 1));
    let old = s.snapshot.context.clone();
    s.disconnect();
    assert!(s.reserve(&old, "call").is_err());
    assert_eq!(s.snapshot.phase, "disconnected");
}

#[tokio::test]
async fn long_commands_are_one_input_and_preserve_current_shell() {
    for kind in ["bash", "zsh"] {
        let home = tempfile::tempdir().unwrap();
        let fixture = Fixture(process::fixture("long-test", kind, home.path()).unwrap());
        let text = format!(
            "export AIE_LONG='{}'\nprintf '%s' \"${{#AIE_LONG}}\"",
            "x".repeat(20_000)
        );
        let result = run(&fixture.0, &text).await;
        assert_eq!(result.exit_code, Some(0), "{kind}: {result:?}");
        assert!(result.output.contains("20000"), "{kind}: {}", result.output);
        assert!(run(&fixture.0, "printf '%s' \"${#AIE_LONG}\"")
            .await
            .output
            .contains("20000"));
    }
}

#[test]
fn late_ready_and_invalid_protocol_cannot_reenable_admission() {
    let mut s = Session::new("session", &connection(), "token".into(), 30, 120);
    s.writer = Some(Box::new(Vec::<u8>::new()));
    s.receive(&ready("a", "", 1));
    s.user_input("echo running\r").unwrap();
    s.receive(&ready("a", "", 2));
    assert_ne!(s.snapshot.phase, "ready");
    s.receive(&record("a", "", 3, "busy", ""));
    s.receive(&ready("a", "", 4));
    assert_eq!(s.snapshot.phase, "ready");
    s.receive(b"\x1b]777;AIE;wrong;a;;5;busy;\x07");
    s.receive(&ready("a", "", 6));
    assert_eq!(s.snapshot.phase, "unknown");
    assert!(s.reserve(&s.snapshot.context.clone(), "call").is_err());
}

#[test]
fn stale_parent_and_retired_frames_never_move_the_execution_target() {
    let mut s = Session::new("session", &connection(), "token".into(), 30, 120);
    s.writer = Some(Box::new(Vec::<u8>::new()));
    s.receive(&ready("a", "", 1));
    s.receive(&record("a", "", 2, "enter", ""));
    s.receive(&ready("b", "a", 1));
    let target = s.snapshot.context.clone();
    s.receive(&record("a", "", 3, "busy", ""));
    assert_eq!(s.snapshot.context, target);
    s.receive(&record("b", "a", 2, "leave", ""));
    s.receive(&ready("a", "", 4));
    assert_eq!(s.snapshot.context.frame_id, "a");
    s.receive(&ready("b", "a", 3));
    assert_eq!(s.snapshot.context.frame_id, "a");
    s.disconnect();
    s.receive(&ready("a", "", 5));
    assert_eq!(s.snapshot.phase, "disconnected");
}

#[tokio::test]
async fn explicit_menu_handoff_and_reselection_in_a_local_pty_fixture() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("rc"),
        "printf 'SHELL-READING-%s\\n' \"$AIE_TEST_HOST\"\n",
    )
    .unwrap();
    let mut c = connection();
    c.login = "interactive".into();
    let script = r#"
while :; do
  printf '\033[2J\033[H[Search]\r\nNUM NAME IP:PORT PROTO USER GROUP\r\n'
  IFS= read -r target || exit
  case "$target" in A|B) ;; *) continue;; esac
  printf '\033[2J\033[HTARGET-%s\r\n' "$target"
  AIE_TEST_HOST="$target" bash --rcfile "$HOME/rc" -i
done
"#;
    let mut command = portable_pty::CommandBuilder::new("sh");
    command.args(["-c", script]);
    command.env("HOME", home.path());
    command.env("TERM", "xterm-256color");
    let fixture =
        Fixture(process::spawn("menu-test", &c, "unused".into(), 30, 120, command).unwrap());
    until(&fixture.0, |s| s.menu).await;
    let old = fixture.0.lock().unwrap().snapshot.context.clone();
    assert!(fixture
        .0
        .lock()
        .unwrap()
        .reserve(&old, "menu-command")
        .is_err());
    for target in ["A", "B"] {
        fixture
            .0
            .lock()
            .unwrap()
            .user_input(&format!("{target}\r"))
            .unwrap();
        until(&fixture.0, |s| {
            !s.menu
                && s.screen
                    .screen()
                    .contents()
                    .contains(&format!("SHELL-READING-{target}"))
        })
        .await;
        assert_ne!(fixture.0.lock().unwrap().snapshot.phase, "ready");
        let stamp = fixture.0.lock().unwrap().snapshot.context.clone();
        fixture.0.lock().unwrap().initialize(&stamp).unwrap();
        until(&fixture.0, |s| s.snapshot.phase == "ready").await;
        let result = run(&fixture.0, "printf 'target=%s' \"$AIE_TEST_HOST\"").await;
        assert!(
            result.output.contains(&format!("target={target}")),
            "{}",
            result.output
        );
        let previous = result.context;
        fixture.0.lock().unwrap().user_input("exit\r").unwrap();
        until(&fixture.0, |s| s.menu).await;
        assert!(fixture
            .0
            .lock()
            .unwrap()
            .reserve(&previous, "old-command")
            .is_err());
        assert!(fixture.0.lock().unwrap().snapshot.frames.is_empty());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn nested_ssh_and_docker_adapters_use_local_boundary_fixtures() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(
        home.path().join(".bashrc"),
        format!(
            "export PATH={}:$PATH\nexport HOSTNAME=${{AIE_TEST_HOST:-A}}\n",
            super::shell::quote(bin.to_str().unwrap())
        ),
    )
    .unwrap();
    let ssh = r#"#!/bin/sh
while [ "$#" -gt 0 ]; do
  case "$1" in -o|-p|-l|-i|-J|-F) shift 2;; -*) shift;; *) target=$1; shift; break;; esac
done
[ "$#" -eq 1 ] || exit 78
exec env -u AIE_FIXTURE AIE_TEST_HOST="$target" SHELL=/bin/bash sh -c "$1"
"#;
    let docker = r#"#!/bin/sh
[ "$1" = exec ] || exit 78
shift
while [ "$#" -gt 0 ]; do
  case "$1" in -it|-ti) shift;; -u|--user|-w|--workdir) shift 2;; *) target=$1; shift; break;; esac
done
exec env -u AIE_FIXTURE AIE_TEST_HOST="$target" "$@"
"#;
    for (name, text) in [("ssh", ssh), ("docker", docker)] {
        let path = bin.join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let fixture = Fixture(process::fixture("boundary-test", "bash", home.path()).unwrap());
    until(&fixture.0, |s| s.snapshot.phase == "ready").await;
    fixture
        .0
        .lock()
        .unwrap()
        .user_input("export AIE_FIXTURE=only-A\r")
        .unwrap();
    until(&fixture.0, |s| s.snapshot.phase == "ready").await;
    let a = fixture.0.lock().unwrap().snapshot.context.frame_id.clone();
    fixture.0.lock().unwrap().user_input("ssh B\r").unwrap();
    until(&fixture.0, |s| {
        s.snapshot.phase == "ready" && s.snapshot.frames.len() == 2
    })
    .await;
    let b = fixture.0.lock().unwrap().snapshot.context.frame_id.clone();
    let result = run(
        &fixture.0,
        "printf '%s:%s' \"$HOSTNAME\" \"${AIE_FIXTURE-unset}\"",
    )
    .await;
    assert!(result.output.contains("B:unset"), "{}", result.output);
    fixture
        .0
        .lock()
        .unwrap()
        .user_input("docker exec -it container bash\r")
        .unwrap();
    until(&fixture.0, |s| {
        s.snapshot.phase == "ready" && s.snapshot.frames.len() == 3
    })
    .await;
    assert!(run(&fixture.0, "printf '%s' \"$HOSTNAME\"")
        .await
        .output
        .contains("container"));
    fixture.0.lock().unwrap().user_input("exit\r").unwrap();
    until(&fixture.0, |s| {
        s.snapshot.phase == "ready" && s.snapshot.context.frame_id == b
    })
    .await;
    fixture.0.lock().unwrap().user_input("exit\r").unwrap();
    until(&fixture.0, |s| {
        s.snapshot.phase == "ready" && s.snapshot.context.frame_id == a
    })
    .await;
    assert!(run(&fixture.0, "printf '%s' \"$AIE_FIXTURE\"")
        .await
        .output
        .contains("only-A"));
}

#[tokio::test]
async fn startup_profiles_are_preserved_and_hook_loss_suspends_execution() {
    for kind in ["bash", "zsh"] {
        let home = tempfile::tempdir().unwrap();
        let file = if kind == "bash" {
            ".bash_profile"
        } else {
            ".zprofile"
        };
        std::fs::write(home.path().join(file), "export AIE_PROFILE=preserved\n").unwrap();
        let fixture = Fixture(process::fixture("profile-test", kind, home.path()).unwrap());
        let result = run(&fixture.0, "printf '%s' \"$AIE_PROFILE\"").await;
        assert!(
            result.output.contains("preserved"),
            "{kind}: {}",
            result.output
        );
        if kind == "bash" {
            fixture
                .0
                .lock()
                .unwrap()
                .user_input("trap - DEBUG\r")
                .unwrap();
        } else {
            fixture
                .0
                .lock()
                .unwrap()
                .user_input("preexec_functions=()\r")
                .unwrap();
        }
        until(&fixture.0, |s| s.snapshot.phase == "unknown").await;
        assert!(fixture
            .0
            .lock()
            .unwrap()
            .reserve(&result.context, "old-command")
            .is_err());
    }
}

#[tokio::test]
async fn existing_entry_functions_are_not_overwritten() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join(".bashrc"),
        "ssh() { printf user-function; }\n",
    )
    .unwrap();
    let fixture = Fixture(process::fixture("conflict-test", "bash", home.path()).unwrap());
    until(&fixture.0, |s| s.snapshot.phase == "unknown").await;
    fixture.0.lock().unwrap().user_input("ssh\r").unwrap();
    until(&fixture.0, |s| {
        s.screen.screen().contents().contains("user-function")
    })
    .await;
    assert_ne!(fixture.0.lock().unwrap().snapshot.phase, "ready");
}

#[test]
fn cancelled_command_packets_cannot_be_sent_after_takeover() {
    let mut s = Session::new("session", &connection(), "token".into(), 30, 120);
    s.writer = Some(Box::new(Vec::<u8>::new()));
    s.receive(&ready("a", "", 1));
    let stamp = s.snapshot.context.clone();
    s.reserve(&stamp, "call").unwrap();
    s.begin(&stamp, "call", "printf forbidden").unwrap();
    let packet = super::session::InputPacket {
        target_epoch: stamp.target_epoch,
        frame_id: stamp.frame_id,
        command_id: Some("call".into()),
        initializing: false,
        data: Vec::new(),
    };
    assert!(s.input_current(&packet));
    s.interrupt().unwrap();
    assert!(!s.input_current(&packet));
}
