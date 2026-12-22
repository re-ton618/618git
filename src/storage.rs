//! What the app remembers between runs, through NSH's platform storage
//! service (a file in the app's data directory on the desktops).

use nsh_core::storage::Storage;
use serde::{Deserialize, Serialize};

const SETTINGS_KEY: &str = "618git.settings.v1";

/// The most repositories the app remembers having opened.
pub(crate) const MOST_RECENT: usize = 12;

/// The user's preferences and where they left off. A field added later
/// takes its default, so earlier saves keep loading.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct StoredSettings {
    /// The chosen theme's id (its file name in `themes/`).
    pub theme: Option<String>,
    /// The repositories opened, by their folder, the latest first.
    pub recent: Vec<String>,
    /// The repository that was open when the app was last used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// The editor and the terminal a repository's folder opens in, by
    /// their ids (`crate::apps`); none for the first found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
    /// The editor and the terminal this machine named as its own when they
    /// were last looked for; one named since takes the place of the choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor_system: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_system: Option<String>,
    /// The editor the user named by its command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_editor: Option<CustomEditor>,
    /// How many hours pass between two checks for a newer version of the
    /// app (0: it does not check), and whether one found installs as the app
    /// quits; none for the defaults (`crate::updates`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_every: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_on_quit: Option<bool>,
    /// The version of the app the user does not want to hear of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignored_update: Option<String>,
}

/// An editor of the user's own: what it is called, and the command that
/// starts it (a program's path or name, and its arguments; the folder goes
/// where `{path}` is, else last).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct CustomEditor {
    pub name: String,
    pub command: String,
}

impl StoredSettings {
    /// Puts `path` first among the recent repositories, once.
    pub(crate) fn remember(&mut self, path: &str) {
        self.recent.retain(|known| known != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(MOST_RECENT);
    }
}

/// Load the saved preferences; missing or malformed ones are the defaults.
pub(crate) fn load_settings() -> StoredSettings {
    let Some(contents) = Storage::get_item(SETTINGS_KEY) else {
        return StoredSettings::default();
    };
    serde_json::from_str(&contents).unwrap_or_else(|error| {
        log::warn!("618git: ignoring malformed settings: {error}");
        StoredSettings::default()
    })
}

/// Changes the saved preferences with `change` and keeps them. A failure
/// to save is logged: the app carries on with what it has in memory.
pub(crate) fn update_settings(change: impl FnOnce(&mut StoredSettings)) {
    let mut settings = load_settings();
    change(&mut settings);
    let saved = serde_json::to_string(&settings)
        .map_err(|error| error.to_string())
        .and_then(|contents| {
            Storage::set_item(SETTINGS_KEY, contents).map_err(|error| error.to_string())
        });
    if let Err(error) = saved {
        log::warn!("618git: unable to save settings: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_opened_again_moves_to_the_front_once() {
        let mut settings = StoredSettings::default();
        for path in ["a", "b", "a"] {
            settings.remember(path);
        }
        assert_eq!(settings.recent, ["a", "b"]);
        for index in 0..2 * MOST_RECENT {
            settings.remember(&index.to_string());
        }
        assert_eq!(settings.recent.len(), MOST_RECENT);
        assert_eq!(settings.recent[0], (2 * MOST_RECENT - 1).to_string());
    }
}
