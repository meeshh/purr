//! Key presses: shortcuts first, then the palette, a panel or the terminal.

use alacritty_terminal::grid::Scroll;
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
            return None;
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
            return match action {
                Some(a @ Action::Quit) => self.perform(a, spawner, clipboard),
                _ => {
                    self.paste_confirm_key(&event);
                    None
                }
            };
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

        let pane = self.active_pane()?;
        let mode = *pane.term.lock().mode();
        let bytes: Option<Vec<u8>> = if mods.control_key() && id.named.is_none() {
            id.ch.and_then(input::ctrl_char).map(|b| vec![b])
        } else if let Some(named) = id.named {
            input::named_key(named, mods, mode).or_else(|| event.text.as_ref().map(|t| t.as_bytes().to_vec()))
        } else {
            event.text.as_ref().map(|t| t.as_bytes().to_vec())
        };
        if let Some(bytes) = bytes {
            let mut term = pane.term.lock();
            term.scroll_display(Scroll::Bottom);
            drop(term);
            pane.write(bytes);
            self.note_input();
        }
        None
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
        if let Some(pane) = self.active_pane() {
            pane.term.lock().scroll_display(Scroll::Bottom);
            pane.write(text.into_bytes());
            self.note_input();
        }
    }
}
