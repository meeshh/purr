//! The macOS menu bar: what is in it and what each item does. `macos.rs` builds it with AppKit
//! and sends a chosen item's tag back; `main.rs` runs the command behind the tag.
//!
//! AppKit handles a menu item's key equivalent itself, before the window sees the key. So an
//! item only shows a shortcut when that shortcut does exactly what the item does.

use crate::bindings::{Action, Panel};
use crate::layout::Layout;
use crate::macos::{MenuEntry, MenuRole, CMD, CTRL, SHIFT};
use crate::palette::PaletteAction;

/// What a menu item does.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuCommand {
    /// Runs in the focused window, as if its shortcut was pressed.
    Action(Action),
    Palette(PaletteAction),
    Toggle(Setting),
    /// Opens the palette on its list of shortcuts.
    Shortcuts,
    Website,
}

/// The settings that show a checkmark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    AgentMode,
    AgentDefault,
    Sound,
    Banner,
}

pub const WEBSITE: &str = "https://github.com/meeshh/purr";

/// The menus, ready for `macos::install_menu`, and the command behind each tag.
pub struct Built {
    pub menus: Vec<(String, Vec<MenuEntry>, MenuRole)>,
    pub commands: Vec<MenuCommand>,
    /// Which tags carry a checkmark, and for what.
    pub checks: Vec<(usize, Setting)>,
}

struct Builder {
    commands: Vec<MenuCommand>,
    checks: Vec<(usize, Setting)>,
}

impl Builder {
    fn item(&mut self, title: &str, command: MenuCommand, key: &'static str, mods: usize) -> MenuEntry {
        let tag = self.commands.len();
        if let MenuCommand::Toggle(s) = command {
            self.checks.push((tag, s));
        }
        self.commands.push(command);
        MenuEntry::Item { title: title.to_string(), tag: Some(tag), selector: None, key, mods }
    }

    fn action(&mut self, title: &str, action: Action, key: &'static str, mods: usize) -> MenuEntry {
        self.item(title, MenuCommand::Action(action), key, mods)
    }

    fn plain(&mut self, title: &str, action: Action) -> MenuEntry {
        self.action(title, action, "", 0)
    }
}

/// AppKit's own actions, sent up the responder chain.
fn native(title: &str, selector: &'static std::ffi::CStr, key: &'static str, mods: usize) -> MenuEntry {
    MenuEntry::Item { title: title.to_string(), tag: None, selector: Some(selector), key, mods }
}

pub fn build() -> Built {
    use Action::*;
    use MenuEntry::Separator;
    let mut b = Builder { commands: Vec::new(), checks: Vec::new() };

    let app = vec![
        native("About purr", c"orderFrontStandardAboutPanel:", "", 0),
        Separator,
        b.item("Agent Mode", MenuCommand::Toggle(Setting::AgentMode), "a", CMD | SHIFT),
        b.item("Agent Mode at Launch", MenuCommand::Toggle(Setting::AgentDefault), "", 0),
        b.item("Sounds", MenuCommand::Toggle(Setting::Sound), "", 0),
        b.item("Banners", MenuCommand::Toggle(Setting::Banner), "", 0),
        Separator,
        native("Hide purr", c"hide:", "h", CMD),
        native("Hide Others", c"hideOtherApplications:", "h", CMD | crate::macos::ALT),
        native("Show All", c"unhideAllApplications:", "", 0),
        Separator,
        b.action("Quit purr", Quit, "q", CMD),
    ];

    let shell = vec![
        b.action("New Window", NewOsWindow, "n", CMD),
        b.action("New Tab", NewTab, "t", CMD),
        b.action("New Split", NewWindow, "\r", CMD),
        b.item("New Workspace", MenuCommand::Palette(PaletteAction::NewWorkspace), "", 0),
        Separator,
        b.action("Close Split", CloseWindow, "d", CMD | SHIFT),
        b.plain("Close Tab", CloseTab),
        b.item("Close Workspace", MenuCommand::Palette(PaletteAction::CloseWorkspace), "", 0),
        b.action("Close Window", CloseOsWindow, "w", CMD | SHIFT),
    ];

    let edit = vec![
        b.action("Copy", Copy, "c", CMD),
        b.action("Paste", Paste, "v", CMD),
        Separator,
        b.action("Clear Screen and Scrollback", ClearToCursor, "k", CMD | SHIFT),
    ];

    let layouts = vec![
        b.plain("Next Layout", NextLayout),
        Separator,
        b.action("Horizontal", GotoLayout(Layout::Horizontal), "h", CMD | SHIFT),
        b.plain("Fat", GotoLayout(Layout::Fat)),
        b.plain("Grid", GotoLayout(Layout::Grid)),
        b.action("Stack", GotoLayout(Layout::Stack), "s", CMD | SHIFT),
    ];
    let view = vec![
        b.action("Command Palette", TogglePalette, "k", CMD),
        b.item("Keyboard Shortcuts", MenuCommand::Shortcuts, "", 0),
        Separator,
        b.action("Focus Workspaces Panel", FocusPanel(Panel::Workspaces), "1", CMD | SHIFT),
        b.action("Focus Sessions Panel", FocusPanel(Panel::Sessions), "2", CMD | SHIFT),
        b.action("Focus Terminal", FocusPanel(Panel::Terminal), "0", CMD | SHIFT),
        Separator,
        MenuEntry::Submenu { title: "Layout".to_string(), entries: layouts },
        Separator,
        b.action("Bigger Font", FontBigger, "=", CMD),
        b.action("Smaller Font", FontSmaller, "-", CMD),
        b.action("Reset Font Size", FontReset, "0", CMD),
        Separator,
        b.action("Toggle Full Screen", ToggleFullscreen, "f", CMD | CTRL),
    ];

    let window = vec![
        b.action("Minimize", Minimize, "m", CMD),
        Separator,
        b.action("Next Tab", NextTab, "}", CMD),
        b.action("Previous Tab", PrevTab, "{", CMD),
        b.action("Next Workspace", NextWorkspace, "]", CMD | CTRL),
        b.action("Previous Workspace", PrevWorkspace, "[", CMD | CTRL),
        Separator,
    ];

    let help = vec![
        b.item("Keyboard Shortcuts", MenuCommand::Shortcuts, "", 0),
        b.item("purr on GitHub", MenuCommand::Website, "", 0),
    ];

    let menus = vec![
        ("purr".to_string(), app, MenuRole::App),
        ("Shell".to_string(), shell, MenuRole::Plain),
        ("Edit".to_string(), edit, MenuRole::Plain),
        ("View".to_string(), view, MenuRole::Plain),
        ("Window".to_string(), window, MenuRole::Windows),
        ("Help".to_string(), help, MenuRole::Help),
    ];
    Built { menus, commands: b.commands, checks: b.checks }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_index_commands_and_checks_cover_every_setting() {
        let built = build();
        let mut tags: Vec<usize> = built
            .menus
            .iter()
            .flat_map(|(_, entries, _)| entries)
            .flat_map(|e| match e {
                MenuEntry::Submenu { entries, .. } => entries.iter().collect::<Vec<_>>(),
                other => vec![other],
            })
            .filter_map(|e| if let MenuEntry::Item { tag, .. } = e { *tag } else { None })
            .collect();
        // Every command has exactly one item (submenus are built before the menu around them).
        tags.sort_unstable();
        assert_eq!(tags, (0..built.commands.len()).collect::<Vec<_>>());
        let settings: Vec<Setting> = built.checks.iter().map(|(_, s)| *s).collect();
        assert_eq!(settings, vec![Setting::AgentMode, Setting::AgentDefault, Setting::Sound, Setting::Banner]);
    }
}
