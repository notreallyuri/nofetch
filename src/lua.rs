//! The Lua environment configs run in: the standard library, `require` for
//! files beside the config, and `sh`.

use mlua::{Lua, Table, Value};
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Long enough for anything that answers from memory, short enough that a hung
/// command is a hiccup rather than a stuck prompt.
const DEFAULT_TIMEOUT_MS: u64 = 500;

pub fn new(config_dir: &Path) -> mlua::Result<Lua> {
    let lua = Lua::new();

    let package: Table = lua.globals().get("package")?;
    let path: String = package.get("path")?;
    let beside = config_dir.join("?.lua");
    package.set("path", format!("{};{path}", beside.display()))?;

    // sh(command, { timeout = ms }) -> output, or nil and the reason
    let sh = lua.create_function(|_, (command, options): (String, Option<Table>)| {
        let timeout = options
            .map(|o| o.get::<Option<u64>>("timeout"))
            .transpose()?
            .flatten()
            .unwrap_or(DEFAULT_TIMEOUT_MS);
        Ok(match run(&command, Duration::from_millis(timeout)) {
            Ok(output) => (Some(output), None),
            Err(reason) => (None, Some(reason)),
        })
    })?;
    lua.globals().set("sh", sh)?;

    Ok(lua)
}

/// A value as text, if it is something with an obvious spelling.
pub fn to_text(value: &Value) -> Result<String, String> {
    let text = match value {
        Value::String(s) => s.to_string_lossy(),
        Value::Integer(_) | Value::Number(_) => value.to_string().map_err(|e| e.to_string())?,
        other => return Err(format!("expected text, got a {}", other.type_name())),
    };
    Ok(text.trim_end_matches(['\r', '\n']).to_string())
}

/// The message of a Lua error, without the stack traceback below it.
pub fn message(error: &mlua::Error) -> String {
    let text = error.to_string();
    text.lines().next().unwrap_or_default().to_string()
}

/// Run a shell command and return what it printed. Failing, printing nothing
/// and running out of time are all errors: none of them leaves anything to show.
fn run(command: &str, timeout: Duration) -> Result<String, String> {
    let start = Instant::now();
    let mut child = shell(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;

    // Read on a thread, because a read can't be given a deadline. It is never
    // joined: it ends with the pipe, or with nofetch.
    let mut stdout = child.stdout.take().expect("stdout was piped");
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        let _ = send.send(bytes);
    });

    let Ok(bytes) = receive.recv_timeout(timeout) else {
        kill(&mut child);
        return Err("timed out".into());
    };

    // The output is complete, but the command may outlive it.
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if start.elapsed() >= timeout {
            kill(&mut child);
            return Err("timed out".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    };

    if !status.success() {
        return Err(status.to_string());
    }
    let output = String::from_utf8_lossy(&bytes);
    let output = output.trim_end_matches(['\r', '\n']);
    if output.is_empty() {
        return Err("no output".into());
    }
    Ok(output.to_string())
}

#[cfg(unix)]
fn shell(command: &str) -> Command {
    use std::os::unix::process::CommandExt;

    let mut shell = Command::new("sh");
    // In a group of its own, so `kill` reaches whatever the shell started.
    shell.arg("-c").arg(command).process_group(0);
    shell
}

#[cfg(windows)]
fn shell(command: &str) -> Command {
    use std::os::windows::process::CommandExt;

    let mut shell = Command::new("cmd");
    // Raw, because cmd doesn't parse quotes the way Rust escapes them.
    shell.arg("/C").raw_arg(command);
    shell
}

fn kill(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: the child leads its own group and hasn't been waited for, so its
    // id can't have been reused.
    unsafe {
        libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    #[test]
    fn output_is_trimmed_and_failures_have_reasons() {
        assert_eq!(run("printf 'a b\\n\\n'", LONG), Ok("a b".into()));
        assert_eq!(run("true", LONG), Err("no output".into()));
        assert!(run("echo partial; exit 3", LONG).is_err());
        assert!(run("no-such-command-here", LONG).is_err());
    }

    #[test]
    fn more_output_than_a_pipe_holds() {
        let output = run("head -c 300000 /dev/zero | tr '\\0' x", LONG).unwrap();
        assert_eq!(output.len(), 300_000);
    }

    #[test]
    fn the_timeout_covers_everything_the_shell_started() {
        for command in ["sleep 5", "sleep 5 | cat", "echo hi; exec >&-; sleep 5"] {
            let start = Instant::now();
            assert_eq!(
                run(command, Duration::from_millis(50)),
                Err("timed out".into()),
                "{command}"
            );
            assert!(start.elapsed() < Duration::from_secs(2), "{command}");
        }
    }

    #[test]
    fn sh_is_callable_from_lua() {
        let lua = new(Path::new("/nonexistent")).unwrap();
        let check = r#"
            assert(sh("echo hi") == "hi")
            local out, why = sh("sleep 5", { timeout = 20 })
            assert(out == nil and why == "timed out")
            assert(not pcall(sh, "echo hi", { timeout = "soon" }))
        "#;
        lua.load(check).exec().unwrap();
    }
}
