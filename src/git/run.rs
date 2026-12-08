//! Running `git` and reading what it wrote.

use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use super::{Error, Result};

/// What a finished `git` wrote and how it ended.
pub(super) struct Output {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub code: i32,
}

/// `git args` in `dir`, set up to be read by a program: paths as they are
/// (not quoted, not as patterns), no colors, messages in English, and
/// nothing that waits for a terminal (a credential prompt, an editor). A
/// credential helper with a window of its own still shows it.
fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command.current_dir(dir);
    // `git stash` finds the untracked files to take by a pathspec of its
    // own with magic in it (`:/`), which read literally matches nothing:
    // it would leave them behind. It is given no paths by the app.
    if args.first() != Some(&"stash") {
        command.arg("--literal-pathspecs");
    }
    command
        .args(["-c", "core.quotepath=false"])
        .args(["-c", "color.ui=never"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        // Reading (`status`) never takes the index's lock from a `git` the
        // user runs beside the app.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_MERGE_AUTOEDIT", "no")
        .env("GIT_EDITOR", "true")
        .env("GIT_PAGER", "cat")
        .env("LC_ALL", "C")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: the app has no console, and without this every
        // `git` would flash one.
        command.creation_flags(0x0800_0000);
    }
    command
}

/// Runs `git args` in `dir`, writing `input` to it first, and waits for it.
pub(super) fn run(dir: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Output> {
    let mut command = command(dir, args);
    command.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            Error::new("Git is not installed, or is not on PATH.")
        } else {
            Error::new(format!("Git did not start: {error}."))
        }
    })?;
    let stdin = child.stdin.take();
    // The input is written beside the reading of what Git writes, not
    // before it. A large one (a patch) does not fit a pipe: written first,
    // it would wait for a Git that has stopped reading because its own
    // output's pipe is full, and each would wait for the other for good.
    let (output, written) = thread::scope(|scope| {
        let writer = input.zip(stdin).map(|(input, mut stdin)| {
            // Dropping `stdin` at the end of the write is what tells Git
            // the input is over.
            scope.spawn(move || stdin.write_all(input))
        });
        let output = child.wait_with_output();
        (output, writer.map(thread::ScopedJoinHandle::join))
    });
    let output = output.map_err(|error| Error::new(format!("Git did not finish: {error}.")))?;
    let output = Output {
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        code: output.status.code().unwrap_or(-1),
    };
    // A Git that failed says why itself; that it also stopped reading is
    // only how it failed.
    if output.code == 0
        && let Some(Ok(Err(error))) = written
    {
        return Err(Error::new(format!("Git took no input: {error}.")));
    }
    Ok(output)
}

/// How often a streamed `git` is looked at for whether to stop it.
const STOP_CHECK: Duration = Duration::from_millis(50);

/// Runs `git args` in `dir` and hands each line it writes to its standard
/// error to `said` as it comes, not once it exits: a long transfer reports
/// its progress there (`--progress`), each report ending in a carriage
/// return that takes the next one back to the line's start. Setting `stop`
/// kills it. What it wrote is also given back whole, to say why it failed.
pub(super) fn stream(
    dir: &Path,
    args: &[&str],
    stop: &AtomicBool,
    mut said: impl FnMut(&str),
) -> Result<Output> {
    let mut command = command(dir, args);
    command.stdin(Stdio::null()).stdout(Stdio::null());
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            Error::new("Git is not installed, or is not on PATH.")
        } else {
            Error::new(format!("Git did not start: {error}."))
        }
    })?;
    let mut errors = child.stderr.take();
    let (lines, heard) = mpsc::channel::<String>();
    // Read on a thread of its own, so that the wait for a line can end
    // when `stop` is set though Git says nothing.
    let reader = thread::spawn(move || {
        let Some(errors) = errors.as_mut() else {
            return;
        };
        let (mut line, mut buffer) = (Vec::new(), [0_u8; 4096]);
        loop {
            let read = match errors.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            for &byte in &buffer[..read] {
                if byte == b'\r' || byte == b'\n' {
                    if !line.is_empty() {
                        let text = String::from_utf8_lossy(&line).into_owned();
                        if lines.send(text).is_err() {
                            return;
                        }
                        line.clear();
                    }
                } else {
                    line.push(byte);
                }
            }
        }
        if !line.is_empty() {
            drop(lines.send(String::from_utf8_lossy(&line).into_owned()));
        }
    });
    let mut stderr = String::new();
    let mut stopped = false;
    loop {
        match heard.recv_timeout(STOP_CHECK) {
            Ok(line) => {
                said(&line);
                stderr.push_str(&line);
                stderr.push('\n');
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !stopped && stop.load(Ordering::Relaxed) {
            stopped = true;
            drop(child.kill());
        }
    }
    drop(reader.join());
    let status = child
        .wait()
        .map_err(|error| Error::new(format!("Git did not finish: {error}.")))?;
    Ok(Output {
        stdout: Vec::new(),
        stderr,
        code: status.code().unwrap_or(-1),
    })
}

/// What `git args` wrote, or what it said went wrong.
pub(super) fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = run(dir, args, None)?;
    if output.code == 0 {
        Ok(output.stdout)
    } else {
        Err(failure(&output))
    }
}

/// [`git`], as text (what is not UTF-8 in it replaced).
pub(super) fn text(dir: &Path, args: &[&str]) -> Result<String> {
    git(dir, args).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// The lines of what Git says that name the problem begin with these.
const NAMING: [&str; 2] = ["fatal: ", "error: "];

/// Why a `git` that exited with an error did: what it wrote to its errors
/// where a line of that names the problem or it wrote nothing else, and
/// what it wrote to its output otherwise. A merge that stopped in conflict
/// (`merge`, `pull`) says so on its output, and its errors then only hold
/// what ran beside it: a fetch's report, `rerere`'s "Recorded preimage".
pub(super) fn failure(output: &Output) -> Error {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let named = output.stderr.lines().any(|line| {
        let line = line.trim();
        NAMING.iter().any(|prefix| line.starts_with(prefix))
    });
    let said = if named || stdout.trim().is_empty() {
        output.stderr.as_str()
    } else {
        &*stdout
    };
    Error::new(summary(said, output.code))
}

/// The one line of what Git said that names the problem: its first `fatal:`
/// or `error:` line, else its last line, as a sentence.
fn summary(said: &str, code: i32) -> String {
    let lines: Vec<&str> = said
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("hint:"))
        .collect();
    let named = lines
        .iter()
        .find_map(|line| NAMING.iter().find_map(|prefix| line.strip_prefix(prefix)));
    let Some(line) = named.or(lines.last().copied()) else {
        return format!("Git failed (exit code {code}).");
    };
    let mut sentence = String::with_capacity(line.len() + 1);
    let mut letters = line.chars();
    if let Some(first) = letters.next() {
        sentence.extend(first.to_uppercase());
        sentence.push_str(letters.as_str());
    }
    if !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    sentence
}

#[cfg(test)]
mod tests {
    use super::summary;

    #[test]
    fn the_summary_is_the_line_that_names_the_problem() {
        assert_eq!(
            summary(
                "To github.com:a/b.git\n ! [rejected] main -> main (fetch first)\nerror: failed to push some refs to 'github.com:a/b.git'\nhint: Updates were rejected\n",
                1
            ),
            "Failed to push some refs to 'github.com:a/b.git'."
        );
        assert_eq!(
            summary(
                "fatal: not a git repository (or any of the parent directories): .git\n",
                128
            ),
            "Not a git repository (or any of the parent directories): .git."
        );
        assert_eq!(
            summary(
                "CONFLICT (content): Merge conflict in a.txt\nAutomatic merge failed; fix conflicts and then commit the result.\n",
                1
            ),
            "Automatic merge failed; fix conflicts and then commit the result."
        );
        assert_eq!(summary("  \n", 3), "Git failed (exit code 3).");
    }
}
