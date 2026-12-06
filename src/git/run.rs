//! Running `git` and reading what it wrote.

use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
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
    command
        .current_dir(dir)
        .args(["--literal-pathspecs", "-c", "core.quotepath=false"])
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
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // What is written is a commit message: far below a pipe's buffer,
        // so it never waits on a child that is not reading yet.
        stdin
            .write_all(input)
            .map_err(|error| Error::new(format!("Git took no input: {error}.")))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| Error::new(format!("Git did not finish: {error}.")))?;
    Ok(Output {
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        code: output.status.code().unwrap_or(-1),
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

/// Why a `git` that exited with an error did.
pub(super) fn failure(output: &Output) -> Error {
    let said = if output.stderr.trim().is_empty() {
        String::from_utf8_lossy(&output.stdout).into_owned()
    } else {
        output.stderr.clone()
    };
    Error::new(summary(&said, output.code))
}

/// The one line of what Git said that names the problem: its first `fatal:`
/// or `error:` line, else its last line, as a sentence.
fn summary(said: &str, code: i32) -> String {
    let lines: Vec<&str> = said
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("hint:"))
        .collect();
    let named = lines.iter().find_map(|line| {
        ["fatal: ", "error: "]
            .iter()
            .find_map(|prefix| line.strip_prefix(prefix))
    });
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
