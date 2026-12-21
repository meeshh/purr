//! The macOS menu bar: what is in it and what each item does. `platform/macos/menu_bar.rs` builds it
//! with `AppKit` and sends a chosen item's tag back; `main.rs` runs the command behind the tag.
//!
//! `AppKit` handles a menu item's key equivalent itself, before the window sees the key. So an
//! item only shows a shortcut when that shortcut does exactly what the item does.

use crate::bindings::{Action, Panel};
use crate::layout::Layout;
use crate::palette::PaletteAction;
use crate::platform::{CMD, CTRL, MenuEntry, MenuRole, SHIFT};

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
    /// Opens the release notes of this version.
    WhatsNew,
    /// Slides the quick terminal in or out.
    QuickTerminal,
}

/// The settings that show a checkmark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    AgentMode,
    AgentDefault,
    Sound,
    Banner,
    SecureKeyboard,
}

pub const WEBSITE: &str = "https://github.com/meeshh/purr";

/// The menus, ready for `platform::install_menu`, and the command behind each tag.
pub struct Built {
    pub menus: Vec<(String, Vec<MenuEntry>, MenuRole)>,
    pub commands: Vec<MenuCommand>,
    /// Which tags carry a checkmark, and for what.
    pub checks: Vec<(usize, Setting)>,
}

/// A menu item's key equivalent and its modifier mask.
type Keys = (&'static str, usize);
const NO_KEYS: Keys = ("", 0);

struct Builder {
    commands: Vec<MenuCommand>,
    checks: Vec<(usize, Setting)>,
}

impl Builder {
    fn item(&mut self, title: &str, command: MenuCommand, (key, mods): Keys) -> MenuEntry {
        let tag = self.commands.len();
        if let MenuCommand::Toggle(s) = command {
            self.checks.push((tag, s));
        }
        self.commands.push(command);
        MenuEntry::Item { title: title.to_string(), tag: Some(tag), selector: None, key, mods }
    }

    fn action(&mut self, title: &str, action: Action, keys: Keys) -> MenuEntry {
        self.item(title, MenuCommand::Action(action), keys)
    }

    fn plain(&mut self, title: &str, action: Action) -> MenuEntry {
        self.action(title, action, NO_KEYS)
    }

    /// The app menu: about, the agent settings, hiding and quitting.
    fn app_menu(&mut self) -> Vec<MenuEntry> {
        use Action::*;
        use MenuEntry::Separator;
        vec![
            native("About purr", c"orderFrontStandardAboutPanel:", NO_KEYS),
            Separator,
            self.item("Agent Mode", MenuCommand::Toggle(Setting::AgentMode), ("a", CMD | SHIFT)),
            self.item("Agent Mode at Launch", MenuCommand::Toggle(Setting::AgentDefault), NO_KEYS),
            self.item("Sounds", MenuCommand::Toggle(Setting::Sound), NO_KEYS),
            self.item("Banners", MenuCommand::Toggle(Setting::Banner), NO_KEYS),
            Separator,
            self.item("Secure Keyboard Entry", MenuCommand::Toggle(Setting::SecureKeyboard), NO_KEYS),
            Separator,
            native("Hide purr", c"hide:", ("h", CMD)),
            native("Hide Others", c"hideOtherApplications:", ("h", CMD | crate::platform::ALT)),
            native("Show All", c"unhideAllApplications:", NO_KEYS),
            Separator,
            self.action("Quit purr", Quit, ("q", CMD)),
        ]
    }

    /// Opening and closing windows, tabs, splits and workspaces.
    fn shell_menu(&mut self) -> Vec<MenuEntry> {
        use Action::*;
        use MenuEntry::Separator;
        vec![
            self.action("New Window", NewOsWindow, ("n", CMD)),
            self.action("New Tab", NewTab, ("t", CMD)),
            self.action("New Split", NewWindow, ("\r", CMD)),
            self.item("New Workspace", MenuCommand::Palette(PaletteAction::NewWorkspace), NO_KEYS),
            Separator,
            self.action("Move Session…", MoveSession, ("m", CMD | SHIFT)),
            self.action("Detach Session to Stray", DetachSession, ("x", CMD | SHIFT)),
            self.action("Hide Session", HideSession, ("j", CMD | SHIFT)),
            self.action("Show Hidden Session…", ShowHidden, ("u", CMD | SHIFT)),
            Separator,
            self.action("Close Split", CloseWindow, ("d", CMD | SHIFT)),
            self.plain("Close Tab", CloseTab),
            self.item("Close Workspace", MenuCommand::Palette(PaletteAction::CloseWorkspace), NO_KEYS),
            self.action("Close Window", CloseOsWindow, ("w", CMD | SHIFT)),
        ]
    }

    /// The clipboard and clearing the screen.
    fn edit_menu(&mut self) -> Vec<MenuEntry> {
        use Action::*;
        use MenuEntry::Separator;
        vec![
            self.action("Copy", Copy, ("c", CMD)),
            self.action("Paste", Paste, ("v", CMD)),
            Separator,
            self.plain("Copy Scrollback", CopyScrollback),
            Separator,
            self.action("Clear Screen and Scrollback", ClearToCursor, ("k", CMD | SHIFT)),
            self.plain("Reset Terminal", ResetTerminal),
        ]
    }

    /// The layouts, under View.
    fn layout_menu(&mut self) -> Vec<MenuEntry> {
        use Action::*;
        use MenuEntry::Separator;
        vec![
            self.plain("Next Layout", NextLayout),
            Separator,
            self.action("Horizontal", GotoLayout(Layout::Horizontal), ("h", CMD | SHIFT)),
            self.plain("Fat", GotoLayout(Layout::Fat)),
            self.plain("Grid", GotoLayout(Layout::Grid)),
            self.action("Stack", GotoLayout(Layout::Stack), ("s", CMD | SHIFT)),
            Separator,
            self.action("Zoom Split", ToggleZoom, ("\r", CMD | SHIFT)),
        ]
    }

    /// The palette, panel focus, layouts, font size and full screen.
    fn view_menu(&mut self) -> Vec<MenuEntry> {
        use Action::*;
        use MenuEntry::Separator;
        vec![
            self.action("Command Palette", TogglePalette, ("k", CMD)),
            self.item("Keyboard Shortcuts", MenuCommand::Shortcuts, NO_KEYS),
            self.action("Git", GitView, ("g", CMD)),
            self.action("Find…", Search, ("f", CMD)),
            self.item("Toggle Quick Terminal", MenuCommand::QuickTerminal, NO_KEYS),
            self.action("Previous Prompt", PrevPrompt, NO_KEYS),
            self.action("Next Prompt", NextPrompt, NO_KEYS),
            self.action("Select Command Output", SelectOutput, ("o", CMD | SHIFT)),
            self.plain("Broadcast Input to Tab", ToggleBroadcast),
            Separator,
            self.action("Focus Workspaces Panel", FocusPanel(Panel::Workspaces), ("1", CMD | SHIFT)),
            self.action("Focus Sessions Panel", FocusPanel(Panel::Sessions), ("2", CMD | SHIFT)),
            self.action("Focus Terminal", FocusPanel(Panel::Terminal), ("0", CMD | SHIFT)),
            Separator,
            MenuEntry::Submenu { title: "Layout".to_string(), entries: self.layout_menu() },
            Separator,
            self.action("Bigger Font", FontBigger, ("=", CMD)),
            self.action("Smaller Font", FontSmaller, ("-", CMD)),
            self.action("Reset Font Size", FontReset, ("0", CMD)),
            Separator,
            self.action("Toggle Full Screen", ToggleFullscreen, ("f", CMD | CTRL)),
        ]
    }

    /// macOS fills in the window list below these.
    fn window_menu(&mut self) -> Vec<MenuEntry> {
        use Action::*;
        use MenuEntry::Separator;
        vec![
            self.action("Minimize", Minimize, ("m", CMD)),
            Separator,
            self.action("Next Tab", NextTab, ("}", CMD)),
            self.action("Previous Tab", PrevTab, ("{", CMD)),
            self.action("Next Workspace", NextWorkspace, ("]", CMD | CTRL)),
            self.action("Previous Workspace", PrevWorkspace, ("[", CMD | CTRL)),
            Separator,
        ]
    }

    /// Help.
    fn help_menu(&mut self) -> Vec<MenuEntry> {
        vec![
            self.item("Keyboard Shortcuts", MenuCommand::Shortcuts, NO_KEYS),
            self.item("What's New in purr", MenuCommand::WhatsNew, NO_KEYS),
            self.item("purr on GitHub", MenuCommand::Website, NO_KEYS),
        ]
    }
}

/// `AppKit`'s own actions, sent up the responder chain.
fn native(title: &str, selector: &'static std::ffi::CStr, (key, mods): Keys) -> MenuEntry {
    MenuEntry::Item { title: title.to_string(), tag: None, selector: Some(selector), key, mods }
}

pub fn build() -> Built {
    let mut b = Builder { commands: Vec::new(), checks: Vec::new() };
    let menus = vec![
        ("purr".to_string(), b.app_menu(), MenuRole::App),
        ("Shell".to_string(), b.shell_menu(), MenuRole::Plain),
        ("Edit".to_string(), b.edit_menu(), MenuRole::Plain),
        ("View".to_string(), b.view_menu(), MenuRole::Plain),
        ("Window".to_string(), b.window_menu(), MenuRole::Windows),
        ("Help".to_string(), b.help_menu(), MenuRole::Help),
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
        assert_eq!(settings, vec![Setting::AgentMode, Setting::AgentDefault, Setting::Sound, Setting::Banner, Setting::SecureKeyboard]);
    }
}
