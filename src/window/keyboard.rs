//! Key presses: shortcuts first, then the palette, a panel or the terminal.

use std::time::Instant;

use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, ModifiersState, NamedKey, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

use crate::bindings::{self, Action, KeyId, Panel};
use crate::input;

use super::{AppRequest, Clipboard, OsWindow, Spawner};

fn key_id(event: &KeyEvent) -> KeyId {
    KeyId {
        ch: match &event.key_without_modifiers() {
            Key::Character(s) => s.chars().next().map(|c| c.to_ascii_lowercase()),
            _ => None,
        },
        named: match &event.logical_key {
            Key::Named(n) => Some(*n),
            _ => None,
        },
        code: match event.physical_key {
            PhysicalKey::Code(c) => Some(c),
            PhysicalKey::Unidentified(_) => None,
        },
    }
}

impl OsWindow {
    pub fn modifiers_changed(&mut self, m: ModifiersState) {
        self.modifiers = m;
        self.update_link_hover();
    }

    pub fn key(&mut self, event: KeyEvent, spawner: &mut Spawner, clipboard: &mut Clipboard) -> Option<AppRequest> {
        if event.state != ElementState::Pressed {
            self.key_released(&event);
            return None;
        }
        if let Some(stats) = self.stats.as_mut() {
            stats.key(Instant::now());
        }
        let id = key_id(&event);
        let mods = self.modifiers;
        let action = bindings::lookup(&id, mods);
        if self.palette.is_some() {
            return match action {
                Some(a @ (Action::TogglePalette | Action::Quit)) => self.perform(a, spawner, clipboard),
                _ => self.palette_key(&event),
            };
        }
        if self.paste_confirm.is_some() {
            if let Some(a @ Action::Quit) = action {
                return self.perform(a, spawner, clipboard);
            }
            self.paste_confirm_key(&event);
            return None;
        }
        if matches!(event.logical_key, Key::Named(NamedKey::Escape)) && self.dismiss_notice() {
            return None;
        }
        if self.search.is_some() && !self.search_active() {
            self.close_search();
        }
        if self.search_active() {
            return match action {
                Some(Action::Search) => None,
                Some(a) => self.perform(a, spawner, clipboard),
                None => self.search_key(&event),
            };
        }
        if let Some(action) = action {
            return self.perform(action, spawner, clipboard);
        }
        if self.panel != Panel::Terminal {
            return self.sidebar_key(&id, spawner, clipboard);
        }
        if mods.super_key() || self.preedit {
            return None;
        }
        if self.in_git_tab() {
            self.git_key(&event, &id, spawner);
            return None;
        }

        let kind = if event.repeat { input::KeyKind::Repeat } else { input::KeyKind::Press };
        self.send_key(&event, &id, kind);
        None
    }

    /// Tells the terminal a key it got the press of has come back up (kitty flag 2 programs ask for this).
    fn key_released(&mut self, event: &KeyEvent) {
        let id = key_id(event);
        let Some(code) = id.code else { return };
        if self.sent_keys.remove(&code) && self.panel == Panel::Terminal {
            self.send_key(event, &id, input::KeyKind::Release);
        }
    }

    /// Types a key into the focused pane, and into the tab's other shells while broadcasting.
    fn send_key(&mut self, event: &KeyEvent, id: &KeyId, kind: input::KeyKind) {
        let released = kind == input::KeyKind::Release;
        if let (Some(code), false) = (id.code, released) {
            self.sent_keys.insert(code);
        }
        let (text, mods) = (event.text.as_deref(), self.modifiers);
        let press = input::KeyPress { ch: id.ch, named: id.named, text, mods, kind };
        let is_esc = id.named == Some(NamedKey::Escape) && !mods.shift_key() && !mods.alt_key() && !mods.control_key();
        // A release is not another esc press.
        let stopped = !released && self.tab_mut().is_some_and(|t| t.esc_pressed(is_esc, Instant::now()));
        let targets = if stopped {
            // The second esc only reaches the focused pane.
            self.window.request_redraw();
            self.relayout();
            self.active_pane_id().into_iter().collect()
        } else {
            self.input_targets()
        };
        self.type_into(&targets, |mode| press.encode(mode));
    }

    pub fn ime_preedit(&mut self, text: &str) {
        self.preedit = !text.is_empty();
    }

    pub fn ime_commit(&mut self, text: String) {
        self.preedit = false;
        if self.paste_confirm.is_some() {
            return;
        }
        if let Some(st) = self.palette.as_mut() {
            st.p.insert(&text);
            self.window.request_redraw();
            return;
        }
        if self.search_active() {
            self.search_text(&text);
            return;
        }
        if let Some(view) = self.git_view() {
            for c in text.chars() {
                view.key(crate::gitview::Key::Char(c));
            }
            self.window.request_redraw();
            return;
        }
        let targets = self.input_targets();
        self.type_into(&targets, |_| Some(text.as_bytes().to_vec()));
    }
}
