//! The apps outside 618git that a repository's folder opens in: a code
//! editor, a terminal and the file manager.
//!
//! The editors are the common ones found on this machine (as macOS apps,
//! on the `PATH` and the usual install folders, as Flatpaks, through
//! JetBrains' Toolbox) and the one the user names by its command in
//! Settings. Each shows with its mark: the logo the app carries for it
//! (`apps/logos`), else the icon its desktop entry names (Linux), else its
//! initial. Looking for them reads the disk, so it runs off the UI thread.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
};

use nsh_core::{element::Owner, prelude::*};

use crate::storage::{self, CustomEditor};

/// The id the custom editor is chosen by.
pub(crate) const CUSTOM: &str = "custom";
/// Where a command's arguments take the folder.
const FOLDER: &str = "{path}";

const VSCODE: &str = include_str!("apps/logos/visualstudiocode.svg");
const VSCODIUM: &str = include_str!("apps/logos/vscodium.svg");
const CURSOR: &str = include_str!("apps/logos/cursor.svg");
const WINDSURF: &str = include_str!("apps/logos/windsurf.svg");
const ZED: &str = include_str!("apps/logos/zedindustries.svg");
const SUBLIME: &str = include_str!("apps/logos/sublimetext.svg");
const INTELLIJ: &str = include_str!("apps/logos/intellijidea.svg");
const PYCHARM: &str = include_str!("apps/logos/pycharm.svg");
const WEBSTORM: &str = include_str!("apps/logos/webstorm.svg");
const CLION: &str = include_str!("apps/logos/clion.svg");
const GOLAND: &str = include_str!("apps/logos/goland.svg");
const PHPSTORM: &str = include_str!("apps/logos/phpstorm.svg");
const RIDER: &str = include_str!("apps/logos/rider.svg");
const JETBRAINS: &str = include_str!("apps/logos/jetbrains.svg");
const LAPCE: &str = include_str!("apps/logos/lapce.svg");
const EMACS: &str = include_str!("apps/logos/gnuemacs.svg");

/// An editor the app knows, and where each desktop keeps it.
struct Known {
    id: &'static str,
    name: &'static str,
    /// Its commands, as the `PATH` has them; on Linux its Flatpak's id too,
    /// which Flatpak puts on a path of its own.
    commands: &'static [&'static str],
    /// Its macOS apps, without `.app`.
    mac: &'static [&'static str],
    /// Where its Windows installer puts it, under `%LOCALAPPDATA%` or
    /// `%ProgramFiles%`.
    windows: &'static [&'static str],
    logo: Option<&'static str>,
}

const fn known(
    id: &'static str,
    name: &'static str,
    commands: &'static [&'static str],
    mac: &'static [&'static str],
    windows: &'static [&'static str],
    logo: Option<&'static str>,
) -> Known {
    Known {
        id,
        name,
        commands,
        mac,
        windows,
        logo,
    }
}

/// The editors looked for, in the order they are listed.
const EDITORS: &[Known] = &[
    known(
        "vscode",
        "Visual Studio Code",
        &["code", "com.visualstudio.code"],
        &["Visual Studio Code"],
        &[
            r"Programs\Microsoft VS Code\Code.exe",
            r"Microsoft VS Code\Code.exe",
        ],
        Some(VSCODE),
    ),
    known(
        "vscode-insiders",
        "VS Code Insiders",
        &["code-insiders"],
        &["Visual Studio Code - Insiders"],
        &[r"Programs\Microsoft VS Code Insiders\Code - Insiders.exe"],
        Some(VSCODE),
    ),
    known(
        "vscodium",
        "VSCodium",
        &["codium", "com.vscodium.codium"],
        &["VSCodium"],
        &[r"Programs\VSCodium\VSCodium.exe", r"VSCodium\VSCodium.exe"],
        Some(VSCODIUM),
    ),
    known(
        "cursor",
        "Cursor",
        &["cursor"],
        &["Cursor"],
        &[r"Programs\cursor\Cursor.exe"],
        Some(CURSOR),
    ),
    known(
        "windsurf",
        "Windsurf",
        &["windsurf"],
        &["Windsurf"],
        &[r"Programs\Windsurf\Windsurf.exe"],
        Some(WINDSURF),
    ),
    known(
        "zed",
        "Zed",
        &["zed", "zeditor", "zedit", "dev.zed.Zed"],
        &["Zed"],
        &[r"Programs\Zed\Zed.exe"],
        Some(ZED),
    ),
    known(
        "sublime",
        "Sublime Text",
        &["subl", "sublime_text", "com.sublimetext.three"],
        &["Sublime Text"],
        &[
            r"Sublime Text\sublime_text.exe",
            r"Sublime Text 3\sublime_text.exe",
        ],
        Some(SUBLIME),
    ),
    known(
        "intellij",
        "IntelliJ IDEA",
        &[
            "idea",
            "intellij-idea-ultimate",
            "intellij-idea-community",
            "com.jetbrains.IntelliJ-IDEA-Ultimate",
            "com.jetbrains.IntelliJ-IDEA-Community",
        ],
        &["IntelliJ IDEA", "IntelliJ IDEA CE"],
        &[],
        Some(INTELLIJ),
    ),
    known(
        "rustrover",
        "RustRover",
        &["rustrover", "com.jetbrains.RustRover"],
        &["RustRover"],
        &[],
        Some(JETBRAINS),
    ),
    known(
        "pycharm",
        "PyCharm",
        &[
            "pycharm",
            "pycharm-professional",
            "pycharm-community",
            "com.jetbrains.PyCharm-Professional",
            "com.jetbrains.PyCharm-Community",
        ],
        &["PyCharm", "PyCharm CE"],
        &[],
        Some(PYCHARM),
    ),
    known(
        "webstorm",
        "WebStorm",
        &["webstorm", "com.jetbrains.WebStorm"],
        &["WebStorm"],
        &[],
        Some(WEBSTORM),
    ),
    known(
        "clion",
        "CLion",
        &["clion", "com.jetbrains.CLion"],
        &["CLion"],
        &[],
        Some(CLION),
    ),
    known(
        "goland",
        "GoLand",
        &["goland", "com.jetbrains.GoLand"],
        &["GoLand"],
        &[],
        Some(GOLAND),
    ),
    known(
        "phpstorm",
        "PhpStorm",
        &["phpstorm", "com.jetbrains.PhpStorm"],
        &["PhpStorm"],
        &[],
        Some(PHPSTORM),
    ),
    known(
        "rider",
        "Rider",
        &["rider", "com.jetbrains.Rider"],
        &["Rider"],
        &[],
        Some(RIDER),
    ),
    known(
        "lapce",
        "Lapce",
        &["lapce", "dev.lapce.lapce"],
        &["Lapce"],
        &[],
        Some(LAPCE),
    ),
    known(
        "emacs",
        "GNU Emacs",
        &["emacs", "org.gnu.emacs"],
        &["Emacs"],
        &[],
        Some(EMACS),
    ),
    known(
        "kate",
        "Kate",
        &["kate", "org.kde.kate"],
        &["Kate"],
        &[],
        None,
    ),
    known(
        "builder",
        "GNOME Builder",
        &["gnome-builder", "org.gnome.Builder"],
        &[],
        &[],
        None,
    ),
];

/// A terminal the app knows: its name, its command, and the arguments
/// that start it in the folder (it starts there anyway: the folder is
/// its working directory).
type KnownTerminal = (&'static str, &'static str, &'static [&'static str]);

const LINUX_TERMINALS: &[KnownTerminal] = &[
    ("Ghostty", "ghostty", &["--working-directory={path}"]),
    ("kitty", "kitty", &["--directory", "{path}"]),
    ("WezTerm", "wezterm", &["start", "--cwd", "{path}"]),
    ("Alacritty", "alacritty", &["--working-directory", "{path}"]),
    ("foot", "foot", &["--working-directory={path}"]),
    (
        "Ptyxis",
        "ptyxis",
        &["--new-window", "--working-directory={path}"],
    ),
    ("Console", "kgx", &["--working-directory={path}"]),
    (
        "GNOME Terminal",
        "gnome-terminal",
        &["--working-directory={path}"],
    ),
    ("Konsole", "konsole", &["--workdir", "{path}"]),
    (
        "Xfce Terminal",
        "xfce4-terminal",
        &["--working-directory={path}"],
    ),
    ("Tilix", "tilix", &["--working-directory={path}"]),
    ("Terminator", "terminator", &["--working-directory={path}"]),
    ("XTerm", "xterm", &[]),
    ("Terminal", "x-terminal-emulator", &[]),
];

/// The macOS terminals, by their apps.
const MAC_TERMINALS: &[&str] = &["Ghostty", "iTerm", "WezTerm", "Warp", "Terminal"];

/// The terminals' logos, by their names in lower case without spaces.
const TERMINAL_LOGOS: &[(&str, &str)] = &[
    ("ghostty", include_str!("apps/logos/ghostty.svg")),
    ("kitty", include_str!("apps/logos/kitty.svg")),
    ("wezterm", include_str!("apps/logos/wezterm.svg")),
    ("alacritty", include_str!("apps/logos/alacritty.svg")),
    ("warp", include_str!("apps/logos/warp.svg")),
    (
        "gnometerminal",
        include_str!("apps/logos/gnometerminal.svg"),
    ),
    ("iterm", include_str!("apps/logos/iterm2.svg")),
    (
        "windowsterminal",
        include_str!("apps/logos/windowsterminal.svg"),
    ),
    ("powershell", include_str!("apps/logos/powershell.svg")),
    (
        "windowspowershell",
        include_str!("apps/logos/powershell.svg"),
    ),
    ("gitbash", include_str!("apps/logos/gitforwindows.svg")),
];

/// How an app shows beside its name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Look {
    /// One of the logos the app carries: an SVG document.
    Logo(&'static str),
    /// The app's own icon on this machine, an SVG or a PNG.
    File(PathBuf),
    /// Its name's first letter.
    Initial(char),
    /// No mark of its own: the glyph of what it is.
    Plain,
}

/// An app a folder opens in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct App {
    pub id: String,
    pub name: String,
    pub look: Look,
    program: PathBuf,
    /// Its arguments, `{path}` standing for the folder.
    args: Vec<String>,
    /// It needs a console of its own (a shell on Windows).
    console: bool,
}

impl App {
    fn new(id: &str, name: &str, look: Look, program: PathBuf, args: &[&str]) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            look,
            program,
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            console: false,
        }
    }

    /// A macOS app, which `open` starts.
    fn mac(id: &str, name: &str, look: Look, app: &Path) -> Self {
        let mut found = Self::new(id, name, look, PathBuf::from("/usr/bin/open"), &["-a"]);
        found.args.push(app.display().to_string());
        found.args.push(FOLDER.to_owned());
        found
    }

    /// Starts the app on `folder`, and lets it run.
    fn open(&self, folder: &Path) -> Result<(), String> {
        let folder_text = folder.display().to_string();
        let mut command = Command::new(&self.program);
        command
            .args(
                self.args
                    .iter()
                    .map(|arg| arg.replace(FOLDER, &folder_text)),
            )
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(if self.console {
                CREATE_NEW_CONSOLE
            } else {
                CREATE_NO_WINDOW
            });
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("{} did not start: {error}.", self.name))?;
        // Waited for off the UI thread, so that it leaves nothing behind.
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

/// What was found on this machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Found {
    /// The custom editor first, where there is one.
    pub editors: Vec<App>,
    pub terminals: Vec<App>,
    /// The ones this machine names as its own, by their ids.
    pub editor_default: Option<String>,
    pub terminal_default: Option<String>,
}

/// Where programs and their icons are looked for.
struct Places {
    /// The `PATH`, then where a desktop app's narrower one leaves out.
    programs: Vec<PathBuf>,
    /// The XDG data folders: their `applications` and `icons`.
    data: Vec<PathBuf>,
    /// The XDG config folders, and the state one.
    config: Vec<PathBuf>,
    state: Option<PathBuf>,
    home: Option<PathBuf>,
}

impl Places {
    fn here() -> Self {
        let home = env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let mut programs: Vec<PathBuf> = env::var_os("PATH")
            .map(|path| env::split_paths(&path).collect())
            .unwrap_or_default();
        if cfg!(unix) {
            programs.extend(
                [
                    "/usr/local/bin",
                    "/opt/homebrew/bin",
                    "/usr/bin",
                    "/bin",
                    "/snap/bin",
                    "/var/lib/flatpak/exports/bin",
                ]
                .map(PathBuf::from),
            );
        }
        if let Some(home) = &home {
            programs.extend(
                [
                    ".local/bin",
                    "bin",
                    ".local/share/flatpak/exports/bin",
                    ".local/share/JetBrains/Toolbox/scripts",
                    "Library/Application Support/JetBrains/Toolbox/scripts",
                ]
                .map(|dir| home.join(dir)),
            );
        }
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            programs.push(Path::new(&local).join(r"JetBrains\Toolbox\scripts"));
        }
        let mut data = vec![
            env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| home.as_ref().map(|home| home.join(".local/share"))),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        data.extend(
            env::var("XDG_DATA_DIRS")
                .ok()
                .filter(|dirs| !dirs.is_empty())
                .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned())
                .split(':')
                .map(PathBuf::from),
        );
        data.push(PathBuf::from("/var/lib/flatpak/exports/share"));
        data.push(PathBuf::from("/var/lib/snapd/desktop"));
        if let Some(home) = &home {
            data.push(home.join(".local/share/flatpak/exports/share"));
        }
        let config = [env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".config")))]
        .into_iter()
        .flatten()
        .chain(
            env::var("XDG_CONFIG_DIRS")
                .ok()
                .filter(|dirs| !dirs.is_empty())
                .unwrap_or_else(|| "/etc/xdg".to_owned())
                .split(':')
                .map(PathBuf::from),
        )
        .collect();
        let state = env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".local/state")));
        Self {
            programs,
            data,
            config,
            state,
            home,
        }
    }

    /// The program `name` names, where it is found.
    fn program(&self, name: &str) -> Option<PathBuf> {
        let extensions: &[&str] = if cfg!(windows) {
            &["exe", "cmd", "bat"]
        } else {
            &[""]
        };
        self.programs.iter().find_map(|dir| {
            extensions
                .iter()
                .map(|extension| {
                    if extension.is_empty() {
                        dir.join(name)
                    } else {
                        dir.join(format!("{name}.{extension}"))
                    }
                })
                .find(|path| runnable(path))
        })
    }

    /// The macOS app `name`, where it is installed.
    fn mac_app(&self, name: &str) -> Option<PathBuf> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let bundle = format!("{name}.app");
        [
            Some(PathBuf::from("/Applications")),
            self.home.as_ref().map(|home| home.join("Applications")),
            Some(PathBuf::from("/System/Applications/Utilities")),
            Some(PathBuf::from("/Applications/Utilities")),
        ]
        .into_iter()
        .flatten()
        .map(|dir| dir.join(&bundle))
        .find(|app| app.is_dir())
    }

    /// A Windows program under the folders installers put them in.
    fn installed(&self, relative: &str) -> Option<PathBuf> {
        ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(env::var_os)
            .map(|dir| Path::new(&dir).join(relative))
            .find(|path| path.is_file())
    }

    /// The icon the desktop entry that starts `program` names, as a file.
    fn desktop_icon(&self, program: &Path) -> Option<PathBuf> {
        let name = program.file_name()?.to_str()?;
        self.data.iter().find_map(|dir| {
            fs::read_dir(dir.join("applications"))
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "desktop"))
                .find_map(|path| {
                    let text = fs::read_to_string(&path).ok()?;
                    let (exec, icon) = desktop_entry(&text);
                    let starts = path.file_stem().is_some_and(|stem| stem == name)
                        || exec.and_then(exec_program) == Some(name);
                    starts.then(|| self.icon_file(icon?)).flatten()
                })
        })
    }

    /// The file of the icon `name` in the hicolor theme, the largest first,
    /// or in `pixmaps`; or `name` itself where it is a path.
    fn icon_file(&self, name: &str) -> Option<PathBuf> {
        const SIZES: &[&str] = &[
            "scalable", "512x512", "256x256", "192x192", "128x128", "96x96", "64x64", "48x48",
            "32x32",
        ];
        let path = Path::new(name);
        if path.is_absolute() {
            return (is_image(path) && path.is_file()).then(|| path.to_owned());
        }
        let themes = self
            .home
            .iter()
            .map(|home| home.join(".icons"))
            .chain(self.data.iter().map(|dir| dir.join("icons")))
            .map(|icons| icons.join("hicolor"));
        let sized = themes.flat_map(|theme| {
            SIZES
                .iter()
                .map(move |size| theme.join(size).join("apps"))
                .collect::<Vec<_>>()
        });
        let pixmaps = self.data.iter().map(|dir| dir.join("pixmaps"));
        sized.chain(pixmaps).find_map(|dir| {
            ["svg", "png"]
                .into_iter()
                .map(|ext| dir.join(format!("{name}.{ext}")))
                .find(|file| file.is_file())
        })
    }
}

/// Whether `path` is a program that can be run.
fn runnable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Whether the app can draw the picture at `path`.
fn is_image(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg") || ext.eq_ignore_ascii_case("png"))
}

/// A desktop entry's `Exec` and `Icon`, from its `[Desktop Entry]` group.
fn desktop_entry(text: &str) -> (Option<&str>, Option<&str>) {
    let (mut exec, mut icon, mut group) = (None, None, false);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            group = line == "[Desktop Entry]";
        } else if group {
            if let Some(value) = line.strip_prefix("Exec=") {
                exec.get_or_insert(value.trim());
            } else if let Some(value) = line.strip_prefix("Icon=") {
                icon.get_or_insert(value.trim());
            }
        }
    }
    (exec, icon)
}

/// The name of the program an `Exec` line starts: past `env` and its
/// settings, and a Flatpak's id where `flatpak run` starts it.
fn exec_program(exec: &str) -> Option<&str> {
    let mut words = exec
        .split_whitespace()
        .map(|word| word.trim_matches('"'))
        .skip_while(|word| *word == "env" || word.ends_with("/env") || word.contains('='));
    let first = words.next()?;
    let name = first.rsplit('/').next()?;
    if name == "flatpak" {
        return words
            .skip_while(|word| *word != "run")
            .skip(1)
            .find(|word| !word.starts_with('-'));
    }
    Some(name)
}

/// The words of a command line, `"…"` and `'…'` keeping one together.
fn split_words(line: &str) -> Vec<String> {
    let (mut words, mut word, mut quote, mut started) = (Vec::new(), String::new(), None, false);
    for c in line.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => word.push(c),
        }
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

fn initial(name: &str) -> Look {
    Look::Initial(
        name.chars()
            .find(|c| c.is_alphanumeric())
            .map_or('?', |c| c.to_ascii_uppercase()),
    )
}

/// How a known editor at `program` shows: its logo, else its own icon.
fn look_of(known: &Known, program: &Path, places: &Places) -> Look {
    known
        .logo
        .map(Look::Logo)
        .or_else(|| places.desktop_icon(program).map(Look::File))
        .unwrap_or_else(|| initial(known.name))
}

/// The known editors found.
fn editors(places: &Places) -> Vec<App> {
    EDITORS
        .iter()
        .filter_map(|known| {
            if let Some(app) = known.mac.iter().find_map(|name| places.mac_app(name)) {
                let look = known.logo.map_or_else(|| initial(known.name), Look::Logo);
                return Some(App::mac(known.id, known.name, look, &app));
            }
            let program = known
                .commands
                .iter()
                .find_map(|command| places.program(command))
                .or_else(|| {
                    cfg!(windows)
                        .then(|| known.windows.iter().find_map(|path| places.installed(path)))
                        .flatten()
                })?;
            let look = look_of(known, &program, places);
            Some(App::new(known.id, known.name, look, program, &[FOLDER]))
        })
        .collect()
}

/// The user's own editor, as its command says to start it.
fn custom(custom: &CustomEditor, places: &Places) -> Option<App> {
    let command = custom.command.trim();
    if command.is_empty() {
        return None;
    }
    // A path with spaces in it, unquoted, is still one program.
    let (program, mut args) = if Path::new(command).exists() {
        (PathBuf::from(command), Vec::new())
    } else {
        let mut words = split_words(command);
        if words.is_empty() {
            return None;
        }
        let first = words.remove(0);
        let program = if Path::new(&first).components().count() == 1 {
            places
                .program(&first)
                .unwrap_or_else(|| PathBuf::from(&first))
        } else {
            PathBuf::from(first)
        };
        (program, words)
    };
    let stem = program
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = match custom.name.trim() {
        "" => stem.clone(),
        name => name.to_owned(),
    };
    // A known editor started from somewhere of the user's still shows its
    // logo.
    let known = EDITORS.iter().find(|known| {
        known
            .commands
            .iter()
            .chain(known.mac)
            .any(|command| command.eq_ignore_ascii_case(&stem))
    });
    let look = known
        .and_then(|known| known.logo)
        .map(Look::Logo)
        .or_else(|| places.desktop_icon(&program).map(Look::File))
        .unwrap_or_else(|| initial(&name));
    if program.extension().is_some_and(|ext| ext == "app") && program.is_dir() {
        return Some(App::mac(CUSTOM, &name, look, &program));
    }
    if !args.iter().any(|arg| arg.contains(FOLDER)) {
        args.push(FOLDER.to_owned());
    }
    Some(App {
        id: CUSTOM.to_owned(),
        name,
        look,
        program,
        args,
        console: false,
    })
}

/// The terminals found: the one `$TERMINAL` names first, then the
/// desktop's own, then the others known.
fn terminals(places: &Places) -> Vec<App> {
    let mut found = Vec::new();
    if cfg!(target_os = "macos") {
        for name in MAC_TERMINALS {
            if let Some(app) = places.mac_app(name) {
                let look = terminal_look(name, None, places);
                found.push(App::mac(name, name, look, &app));
            }
        }
    } else if cfg!(windows) {
        let shells: [(&str, &str, &[&str], bool); 4] = [
            ("Windows Terminal", "wt", &["-d", FOLDER], false),
            ("PowerShell", "pwsh", &["-NoExit"], true),
            ("Windows PowerShell", "powershell", &["-NoExit"], true),
            ("Command Prompt", "cmd", &["/K"], true),
        ];
        for (name, command, args, console) in shells {
            if let Some(program) = places.program(command) {
                let look = terminal_look(name, None, places);
                let mut app = App::new(command, name, look, program, args);
                app.console = console;
                found.push(app);
            }
        }
        if let Some(program) = places.installed(r"Git\git-bash.exe") {
            let look = terminal_look("Git Bash", None, places);
            found.push(App::new(
                "git-bash",
                "Git Bash",
                look,
                program,
                &["--cd={path}"],
            ));
        }
    } else {
        if let Ok(chosen) = env::var("TERMINAL")
            && let Some(program) = places.program(chosen.trim())
        {
            let known = LINUX_TERMINALS
                .iter()
                .find(|(_, command, _)| program.ends_with(command));
            let own = program
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (name, args) =
                known.map_or((own.as_str(), &[][..]), |(name, _, args)| (*name, *args));
            let look = terminal_look(name, Some(&program), places);
            found.push(App::new(chosen.trim(), name, look, program.clone(), args));
        }
        let desktop = env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let own: &[&str] = if desktop.contains("kde") {
            &["konsole"]
        } else if desktop.contains("gnome") {
            &["ptyxis", "kgx", "gnome-terminal"]
        } else if desktop.contains("xfce") {
            &["xfce4-terminal"]
        } else {
            &[]
        };
        let ordered = own
            .iter()
            .filter_map(|command| {
                LINUX_TERMINALS
                    .iter()
                    .find(|(_, known, _)| known == command)
            })
            .chain(LINUX_TERMINALS);
        for (name, command, args) in ordered {
            if found.iter().any(|app| app.id == *command) {
                continue;
            }
            if let Some(program) = places.program(command) {
                // Debian's alternative names one of those listed already.
                if *command == "x-terminal-emulator" && !found.is_empty() {
                    continue;
                }
                let look = terminal_look(name, Some(&program), places);
                found.push(App::new(command, name, look, program, args));
            }
        }
    }
    found
}

/// How a terminal shows: the logo the app carries for it, else its own
/// icon, else the terminal glyph.
fn terminal_look(name: &str, program: Option<&Path>, places: &Places) -> Look {
    let key = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    TERMINAL_LOGOS
        .iter()
        .find(|(of, _)| *of == key)
        .map(|(_, logo)| Look::Logo(logo))
        .or_else(|| {
            program
                .and_then(|program| places.desktop_icon(program))
                .map(Look::File)
        })
        .unwrap_or(Look::Plain)
}

/// The name of the program a command line starts.
fn program_name(command: &str) -> Option<String> {
    let first = split_words(command).into_iter().next()?;
    Some(Path::new(&first).file_name()?.to_str()?.to_owned())
}

/// The editor this machine says to edit in, by its id among `found`:
/// the one Omarchy's defaults chose, `$VISUAL`, `$EDITOR`, or the app
/// plain text opens in. A terminal editor is none of those found.
fn system_editor(places: &Places, found: &[App]) -> Option<String> {
    let omarchy = places
        .state
        .as_ref()
        .and_then(|state| fs::read_to_string(state.join("omarchy/defaults/editor")).ok());
    let variables = ["VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(|name| env::var(name).ok());
    let plain = places
        .mime_default("text/plain")
        .and_then(|id| places.desktop_program(&id));
    omarchy
        .into_iter()
        .chain(variables)
        .chain(plain)
        .filter_map(|command| program_name(&command))
        .find_map(|name| {
            let known = EDITORS.iter().find(|known| {
                known
                    .commands
                    .iter()
                    .any(|command| command.eq_ignore_ascii_case(&name))
            })?;
            found
                .iter()
                .any(|app| app.id == known.id)
                .then(|| known.id.to_owned())
        })
}

/// The terminal this machine says to use, by its id among `found`: the
/// first of `xdg-terminals.list` (as `xdg-terminal-exec` reads it), else
/// `$TERMINAL`.
fn system_terminal(places: &Places, found: &[App]) -> Option<String> {
    let of_program = |name: &str| {
        found
            .iter()
            .find(|app| app.program.file_name().is_some_and(|file| file == name))
            .map(|app| app.id.clone())
    };
    let desktops: Vec<String> = env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .filter(|desktop| !desktop.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let lists = places.config.iter().flat_map(|dir| {
        desktops
            .iter()
            .map(|desktop| dir.join(format!("{desktop}-xdg-terminals.list")))
            .chain([dir.join("xdg-terminals.list")])
            .collect::<Vec<_>>()
    });
    let listed = lists
        .filter_map(|list| fs::read_to_string(list).ok())
        .find_map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with(['#', '-']))
                .map(|line| line.trim_start_matches('+'))
                .map(|line| line.split(':').next().unwrap_or(line))
                .find_map(|id| {
                    places
                        .desktop_program(id)
                        .and_then(|name| of_program(&name))
                })
        });
    listed.or_else(|| {
        env::var("TERMINAL")
            .ok()
            .and_then(|command| program_name(&command))
            .and_then(|name| of_program(&name))
    })
}

impl Places {
    /// The name of the program the desktop entry `id` starts.
    fn desktop_program(&self, id: &str) -> Option<String> {
        self.data.iter().find_map(|dir| {
            let text = fs::read_to_string(dir.join("applications").join(id)).ok()?;
            desktop_entry(&text)
                .0
                .and_then(exec_program)
                .map(str::to_owned)
        })
    }

    /// The desktop entry that opens `mime` by default, as `mimeapps.list`
    /// says.
    fn mime_default(&self, mime: &str) -> Option<String> {
        let key = format!("{mime}=");
        self.config
            .iter()
            .map(|dir| dir.join("mimeapps.list"))
            .chain(
                self.data
                    .iter()
                    .map(|dir| dir.join("applications/mimeapps.list")),
            )
            .filter_map(|list| fs::read_to_string(list).ok())
            .find_map(|text| {
                let mut group = false;
                text.lines().map(str::trim).find_map(|line| {
                    if line.starts_with('[') {
                        group = line == "[Default Applications]";
                        return None;
                    }
                    let ids = line.strip_prefix(&key).filter(|_| group)?;
                    ids.split(';')
                        .map(str::trim)
                        .find(|id| !id.is_empty())
                        .map(str::to_owned)
                })
            })
    }
}

/// Looks for the editors and the terminals, `user`'s editor among them,
/// and the ones this machine names as its own.
fn find(user: Option<&CustomEditor>) -> Found {
    let places = Places::here();
    let mut editors = editors(&places);
    let terminals = terminals(&places);
    let editor_default = system_editor(&places, &editors);
    let terminal_default = cfg!(all(unix, not(target_os = "macos")))
        .then(|| system_terminal(&places, &terminals))
        .flatten();
    if let Some(app) = user.and_then(|user| custom(user, &places)) {
        editors.insert(0, app);
    }
    Found {
        editors,
        terminals,
        editor_default,
        terminal_default,
    }
}

/// A path as a command names it: quoted where a space would split it.
pub(crate) fn quoted(path: &Path) -> String {
    let path = path.display().to_string();
    if path.contains(' ') {
        format!("\"{path}\"")
    } else {
        path
    }
}

/// What the file manager is called here.
pub(crate) fn file_manager() -> &'static str {
    if cfg!(target_os = "macos") {
        "Finder"
    } else if cfg!(windows) {
        "Explorer"
    } else {
        "Files"
    }
}

/// The apps found and the ones chosen in Settings, which hold in every
/// repository. `Copy`: signals.
#[derive(Clone, Copy)]
pub(crate) struct Apps {
    owner: Owner,
    found: Signal<Rc<Found>>,
    /// The editor and the terminal chosen, by id; none for the machine's
    /// own, else the first found.
    editor_id: Signal<Option<String>>,
    terminal_id: Signal<Option<String>>,
    /// The machine's own when last looked: where it names another since,
    /// that one takes the place of the choice.
    editor_seen: Signal<Option<String>>,
    terminal_seen: Signal<Option<String>>,
    /// The user's own editor, as Settings has it.
    pub custom: Signal<Option<CustomEditor>>,
    /// The apps are being looked for.
    pub looking: Signal<bool>,
    /// Why the last app asked for did not open.
    pub failed: Signal<Option<String>>,
    turn: Signal<u64>,
}

impl Apps {
    /// Made once, by the store: reads the choices saved, and looks for the
    /// apps.
    pub(crate) fn new() -> Self {
        let settings = storage::load_settings();
        let apps = Self {
            owner: Owner::current(),
            found: signal(Rc::default()),
            editor_id: signal(settings.editor),
            terminal_id: signal(settings.terminal),
            editor_seen: signal(settings.editor_system),
            terminal_seen: signal(settings.terminal_system),
            custom: signal(settings.custom_editor),
            looking: signal(false),
            failed: signal(None),
            turn: signal(0),
        };
        apps.look();
        apps
    }

    /// Looks for the apps again, off the UI thread.
    pub(crate) fn look(self) {
        let turn = self.turn.get_untracked() + 1;
        self.turn.set(turn);
        self.looking.set(true);
        let user = self.custom.get_untracked();
        let running = blocking(move || find(user.as_ref()));
        self.owner.run(|| {
            spawn(async move {
                let found = running.await;
                if self.turn.get_untracked() == turn {
                    batch(|| {
                        if let Ok(found) = found {
                            self.follow(&found);
                            self.found.set(Rc::new(found));
                        }
                        self.looking.set(false);
                    });
                }
            });
        });
    }

    /// Notes the machine's own apps; one it has changed since gives up the
    /// user's choice to it.
    fn follow(self, found: &Found) {
        let (editor_now, terminal_now) = (&found.editor_default, &found.terminal_default);
        let (editor_before, terminal_before) = (
            self.editor_seen.get_untracked(),
            self.terminal_seen.get_untracked(),
        );
        if &editor_before == editor_now && &terminal_before == terminal_now {
            return;
        }
        let replaces = |before: &Option<String>, now: &Option<String>| {
            before.is_some() && now.is_some() && before != now
        };
        let editor = replaces(&editor_before, editor_now);
        let terminal = replaces(&terminal_before, terminal_now);
        self.editor_seen.set(editor_now.clone());
        self.terminal_seen.set(terminal_now.clone());
        if editor {
            self.editor_id.set(None);
        }
        if terminal {
            self.terminal_id.set(None);
        }
        let (editor_now, terminal_now) = (editor_now.clone(), terminal_now.clone());
        storage::update_settings(|settings| {
            settings.editor_system = editor_now;
            settings.terminal_system = terminal_now;
            if editor {
                settings.editor = None;
            }
            if terminal {
                settings.terminal = None;
            }
        });
    }

    /// The editors found (tracked).
    pub(crate) fn editors(self) -> Vec<App> {
        self.found.with(|found| found.editors.clone())
    }

    /// The terminals found (tracked).
    pub(crate) fn terminals(self) -> Vec<App> {
        self.found.with(|found| found.terminals.clone())
    }

    /// The editor a folder opens in (tracked): the one chosen, else the
    /// machine's own, else the first found.
    pub(crate) fn editor(self) -> Option<App> {
        let id = self.editor_id.get();
        self.found.with(|found| {
            chosen(
                &found.editors,
                id.as_deref(),
                found.editor_default.as_deref(),
            )
        })
    }

    /// The terminal a folder opens in (tracked).
    pub(crate) fn terminal(self) -> Option<App> {
        let id = self.terminal_id.get();
        self.found.with(|found| {
            chosen(
                &found.terminals,
                id.as_deref(),
                found.terminal_default.as_deref(),
            )
        })
    }

    pub(crate) fn choose_editor(self, id: &str) {
        self.editor_id.set(Some(id.to_owned()));
        storage::update_settings(|settings| settings.editor = Some(id.to_owned()));
    }

    pub(crate) fn choose_terminal(self, id: &str) {
        self.terminal_id.set(Some(id.to_owned()));
        storage::update_settings(|settings| settings.terminal = Some(id.to_owned()));
    }

    /// Keeps the user's own editor, and chooses it; or, with none, forgets
    /// it. Looks for the apps again, to find it.
    pub(crate) fn save_custom(self, user: Option<CustomEditor>) {
        let user = user.filter(|user| !user.command.trim().is_empty());
        self.custom.set(user.clone());
        let chosen = self.editor_id.get_untracked();
        storage::update_settings(|settings| settings.custom_editor = user.clone());
        if user.is_some() {
            self.choose_editor(CUSTOM);
        } else if chosen.as_deref() == Some(CUSTOM) {
            self.editor_id.set(None);
            storage::update_settings(|settings| settings.editor = None);
        }
        self.look();
    }

    /// Opens `folder` in the editor.
    pub(crate) fn open_in_editor(self, folder: &Path) {
        let editor = untracked(|| self.editor());
        self.report(
            editor,
            folder,
            "No editor was found. Add yours in Settings.",
        );
    }

    /// Opens a terminal in `folder`.
    pub(crate) fn open_in_terminal(self, folder: &Path) {
        let terminal = untracked(|| self.terminal());
        self.report(terminal, folder, "No terminal was found.");
    }

    /// Opens `folder` in the file manager.
    pub(crate) fn show_in_file_manager(self, folder: PathBuf) {
        self.failed.set(None);
        self.owner.run(|| {
            spawn(async move {
                if let Err(error) = open_path(folder).await {
                    self.failed
                        .set(Some(format!("{} did not open: {error}", file_manager())));
                }
            });
        });
    }

    fn report(self, app: Option<App>, folder: &Path, none: &str) {
        let failed = match app {
            Some(app) => app.open(folder).err(),
            None => Some(none.to_owned()),
        };
        self.failed.set(failed);
    }
}

/// The app whose id is `id` among `found`, else the machine's own
/// (`default`), else the first.
fn chosen(found: &[App], id: Option<&str>, default: Option<&str>) -> Option<App> {
    let by = |id: &str| found.iter().find(|app| app.id == id);
    id.and_then(by)
        .or_else(|| default.and_then(by))
        .or_else(|| found.first())
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_splits_into_its_words_quotes_and_all() {
        assert_eq!(
            split_words(r#""C:\Program Files\Ed\ed.exe" --new-window '{path}'"#),
            [r"C:\Program Files\Ed\ed.exe", "--new-window", "{path}"]
        );
        assert_eq!(split_words("  hx  "), ["hx"]);
        assert_eq!(split_words(r#"ed """#), ["ed", ""]);
    }

    #[test]
    fn a_desktop_entry_names_its_program_and_icon() {
        let entry = "[Desktop Entry]\nName=Code\nExec=env FOO=1 /usr/share/code/code --unity-launch %F\nIcon=vscode\n[Desktop Action new]\nExec=other\nIcon=other\n";
        let (exec, icon) = desktop_entry(entry);
        assert_eq!(exec.and_then(exec_program), Some("code"));
        assert_eq!(icon, Some("vscode"));
        assert_eq!(
            exec_program(
                "/usr/bin/flatpak run --branch=stable --command=code com.visualstudio.code %F"
            ),
            Some("com.visualstudio.code")
        );
    }

    #[test]
    fn a_custom_editor_takes_the_folder_where_it_says_or_last() {
        let places = Places {
            programs: Vec::new(),
            data: Vec::new(),
            config: Vec::new(),
            state: None,
            home: None,
        };
        let user = |command: &str| CustomEditor {
            name: String::new(),
            command: command.to_owned(),
        };
        let app = custom(&user("hx --flag"), &places).unwrap();
        assert_eq!(app.name, "hx");
        assert_eq!(app.args, ["--flag", FOLDER]);
        assert_eq!(app.look, Look::Initial('H'));
        let app = custom(&user("/opt/code/code --folder-uri={path} -n"), &places).unwrap();
        assert_eq!(app.args, ["--folder-uri={path}", "-n"]);
        assert_eq!(app.look, Look::Logo(VSCODE));
        assert!(custom(&user("   "), &places).is_none());
    }

    #[test]
    fn the_editor_chosen_is_the_one_named_else_the_machines_else_the_first() {
        let app = |id: &str| App::new(id, id, initial(id), PathBuf::from(id), &[FOLDER]);
        let found = [app("zed"), app("vscode")];
        assert_eq!(chosen(&found, None, None).unwrap().id, "zed");
        assert_eq!(chosen(&found, Some("vscode"), None).unwrap().id, "vscode");
        assert_eq!(chosen(&found, Some("gone"), None).unwrap().id, "zed");
        // The machine's own comes before the first, after the one chosen.
        assert_eq!(chosen(&found, None, Some("vscode")).unwrap().id, "vscode");
        assert_eq!(
            chosen(&found, Some("zed"), Some("vscode")).unwrap().id,
            "zed"
        );
        assert!(chosen(&[], None, None).is_none());
    }

    #[test]
    fn the_machine_names_its_own_editor_and_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let (config, data, state) = (
            dir.path().join("config"),
            dir.path().join("data"),
            dir.path().join("state"),
        );
        fs::create_dir_all(data.join("applications")).unwrap();
        fs::create_dir_all(state.join("omarchy/defaults")).unwrap();
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("xdg-terminals.list"),
            "# The order\n-kitty.desktop\ncom.mitchellh.ghostty.desktop\n",
        )
        .unwrap();
        fs::write(
            data.join("applications/com.mitchellh.ghostty.desktop"),
            "[Desktop Entry]\nExec=/usr/bin/ghostty --gtk-single-instance=true\n",
        )
        .unwrap();
        fs::write(config.join("mimeapps.list"), "[Added Associations]\ntext/plain=kate.desktop\n[Default Applications]\ntext/plain=code.desktop;kate.desktop\n").unwrap();
        fs::write(state.join("omarchy/defaults/editor"), "zeditor\n").unwrap();
        let places = Places {
            programs: Vec::new(),
            data: vec![data],
            config: vec![config],
            state: Some(state),
            home: None,
        };
        let app =
            |id: &str, program: &str| App::new(id, id, Look::Plain, PathBuf::from(program), &[]);
        let terminals = [
            app("kitty", "/usr/bin/kitty"),
            app("ghostty", "/usr/bin/ghostty"),
        ];
        assert_eq!(
            system_terminal(&places, &terminals).as_deref(),
            Some("ghostty")
        );
        assert_eq!(
            places.mime_default("text/plain").as_deref(),
            Some("code.desktop")
        );
        let editors = [
            app("vscode", "/usr/bin/code"),
            app("zed", "/usr/bin/zeditor"),
        ];
        assert_eq!(system_editor(&places, &editors).as_deref(), Some("zed"));
    }
}
