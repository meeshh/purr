use super::*;

const MAC: Platform = Platform::Mac;
const LINUX: Platform = Platform::Linux;

fn ch(c: char) -> KeyId {
    KeyId { ch: Some(c), named: None, code: None }
}

fn code(c: KeyCode) -> KeyId {
    KeyId { ch: None, named: None, code: Some(c) }
}

fn named(n: NamedKey) -> KeyId {
    KeyId { ch: None, named: Some(n), code: None }
}

const CMD: ModifiersState = ModifiersState::SUPER;
const SHIFT: ModifiersState = ModifiersState::SHIFT;
const CS: ModifiersState = ModifiersState::CONTROL.union(ModifiersState::SHIFT);
const CSA: ModifiersState = CS.union(ModifiersState::ALT);
const CA: ModifiersState = ModifiersState::CONTROL.union(ModifiersState::ALT);

/// An earlier row with the same chord and a shared key but another action hides the later one for good. The same
/// action twice is harmless: on Linux the `kitty_mod` rows repeat some primary rows.
#[test]
fn no_binding_is_shadowed_by_an_earlier_one() {
    for p in [MAC, LINUX] {
        for (i, (chord, keys, action)) in BINDINGS.iter().enumerate() {
            let Some(m) = chord.on(p) else { continue };
            for key in *keys {
                let earlier = BINDINGS[..i].iter().find(|(c, ks, a)| c.on(p) == Some(m) && ks.contains(key) && a != action);
                assert!(earlier.is_none(), "{action:?} is unreachable on {p:?}: an earlier binding takes the same key");
            }
        }
    }
}

#[test]
fn cmd_shift_enter_zooms_and_cmd_enter_opens_a_split() {
    let enter = named(NamedKey::Enter);
    assert_eq!(lookup_on(MAC, &enter, CMD | SHIFT), Some(Action::ToggleZoom));
    assert_eq!(lookup_on(MAC, &enter, CMD), Some(Action::NewWindow));
    assert_eq!(keys_for_on(MAC, Action::ToggleZoom), "cmd+shift+enter");
}

#[test]
fn cmd_k_opens_the_palette_and_cmd_shift_k_clears() {
    assert_eq!(lookup_on(MAC, &ch('k'), CMD), Some(Action::TogglePalette));
    assert_eq!(lookup_on(MAC, &ch('k'), CMD | SHIFT), Some(Action::ClearToCursor));
}

#[test]
fn cmd_shift_digits_focus_panels() {
    let m = CMD | SHIFT;
    assert_eq!(lookup_on(MAC, &code(KeyCode::Digit1), m), Some(Action::FocusPanel(Panel::Workspaces)));
    assert_eq!(lookup_on(MAC, &code(KeyCode::Digit2), m), Some(Action::FocusPanel(Panel::Sessions)));
    assert_eq!(lookup_on(MAC, &code(KeyCode::Digit0), m), Some(Action::FocusPanel(Panel::Terminal)));
}

#[test]
fn shortcut_hints() {
    assert_eq!(keys_for_on(MAC, Action::NewTab), "cmd+t");
    assert_eq!(keys_for_on(MAC, Action::FocusWorkspace(2)), "ctrl+cmd+3");
    assert_eq!(keys_for_on(MAC, Action::FocusTab(0)), "");
}

#[test]
fn cmd_g_opens_the_git_view() {
    assert_eq!(lookup_on(MAC, &ch('g'), CMD), Some(Action::GitView));
    assert_eq!(keys_for_on(MAC, Action::GitView), "cmd+g");
}

#[test]
fn cmd_f_searches_the_scrollback() {
    assert_eq!(lookup_on(MAC, &ch('f'), CMD), Some(Action::Search));
    assert_eq!(keys_for_on(MAC, Action::Search), "cmd+f");
}

#[test]
fn cmd_shift_arrows_and_o_work_with_prompt_marks() {
    let m = CMD | SHIFT;
    assert_eq!(lookup_on(MAC, &named(NamedKey::ArrowUp), m), Some(Action::PrevPrompt));
    assert_eq!(lookup_on(MAC, &named(NamedKey::ArrowDown), m), Some(Action::NextPrompt));
    assert_eq!(lookup_on(MAC, &ch('o'), m), Some(Action::SelectOutput));
    assert_eq!(keys_for_on(MAC, Action::SelectOutput), "cmd+shift+o");
}

#[test]
fn session_moves_have_keys() {
    let keys = [('m', Action::MoveSession), ('x', Action::DetachSession), ('j', Action::HideSession), ('u', Action::ShowHidden)];
    for (c, action) in keys {
        assert_eq!(lookup_on(MAC, &ch(c), CMD | SHIFT), Some(action));
        assert_eq!(lookup_on(LINUX, &ch(c), CSA), Some(action));
        assert_eq!(keys_for_on(MAC, action), format!("cmd+shift+{c}"));
        assert_eq!(keys_for_on(LINUX, action), format!("ctrl+shift+alt+{c}"));
    }
}

#[test]
fn cmd_shift_a_toggles_agent_mode() {
    assert_eq!(lookup_on(MAC, &ch('a'), CMD | SHIFT), Some(Action::ToggleAgentMode));
}

#[test]
fn ctrl_cmd_digits_focus_workspaces() {
    let m = CMD | ModifiersState::CONTROL;
    assert_eq!(lookup_on(MAC, &code(KeyCode::Digit1), m), Some(Action::FocusWorkspace(0)));
    assert_eq!(lookup_on(MAC, &code(KeyCode::Digit9), m), Some(Action::FocusWorkspace(8)));
    assert_eq!(lookup_on(MAC, &code(KeyCode::Digit2), CMD), Some(Action::FocusWindow(1)));
}

#[test]
fn ctrl_cmd_brackets_cycle_workspaces_and_f_stays_fullscreen() {
    let m = CMD | ModifiersState::CONTROL;
    assert_eq!(lookup_on(MAC, &ch(']'), m), Some(Action::NextWorkspace));
    assert_eq!(lookup_on(MAC, &code(KeyCode::BracketLeft), m), Some(Action::PrevWorkspace));
    assert_eq!(lookup_on(MAC, &ch('f'), m), Some(Action::ToggleFullscreen));
}

#[test]
fn mac_keeps_its_readline_keys_and_kitty_bindings() {
    assert!(matches!(lookup_on(MAC, &ch('w'), CMD), Some(Action::SendText(_))));
    assert_eq!(lookup_on(MAC, &ch('q'), CS), Some(Action::CloseTab));
    assert_eq!(lookup_on(MAC, &ch('k'), CS), Some(Action::ScrollLineUp));
    assert_eq!(lookup_on(MAC, &ch('f'), CS), Some(Action::MoveWindowForward));
    assert_eq!(lookup_on(MAC, &ch('j'), CS), Some(Action::ScrollLineDown));
    assert_eq!(lookup_on(MAC, &ch('t'), CSA), None);
}

#[test]
fn linux_ctrl_shift_is_the_primary_modifier() {
    assert_eq!(lookup_on(LINUX, &ch('t'), CS), Some(Action::NewTab));
    assert_eq!(lookup_on(LINUX, &ch('c'), CS), Some(Action::Copy));
    assert_eq!(lookup_on(LINUX, &ch('v'), CS), Some(Action::Paste));
    assert_eq!(lookup_on(LINUX, &ch('q'), CS), Some(Action::Quit));
    assert_eq!(lookup_on(LINUX, &ch('f'), CS), Some(Action::Search));
    assert_eq!(lookup_on(LINUX, &ch('k'), CS), Some(Action::TogglePalette));
    assert_eq!(lookup_on(LINUX, &named(NamedKey::Enter), CS), Some(Action::NewWindow));
    assert_eq!(lookup_on(LINUX, &code(KeyCode::Digit2), CS), Some(Action::FocusWindow(1)));
}

#[test]
fn linux_plain_ctrl_and_super_are_not_bound() {
    assert_eq!(lookup_on(LINUX, &ch('c'), ModifiersState::CONTROL), None);
    assert_eq!(lookup_on(LINUX, &ch('t'), CMD), None);
}

#[test]
fn linux_ctrl_shift_alt_is_the_primary_shift_modifier() {
    assert_eq!(lookup_on(LINUX, &ch('q'), CSA), Some(Action::CloseTab));
    assert_eq!(lookup_on(LINUX, &ch('f'), CSA), Some(Action::MoveWindowForward));
    assert_eq!(lookup_on(LINUX, &ch('b'), CSA), Some(Action::MoveWindowBackward));
    assert_eq!(lookup_on(LINUX, &ch('a'), CSA), Some(Action::ToggleAgentMode));
    assert_eq!(lookup_on(LINUX, &code(KeyCode::Digit1), CSA), Some(Action::FocusPanel(Panel::Workspaces)));
    assert_eq!(lookup_on(LINUX, &named(NamedKey::Enter), CSA), Some(Action::ToggleZoom));
}

#[test]
fn linux_ctrl_alt_picks_workspaces() {
    assert_eq!(lookup_on(LINUX, &code(KeyCode::Digit3), CA), Some(Action::FocusWorkspace(2)));
    assert_eq!(lookup_on(LINUX, &ch(']'), CA), Some(Action::NextWorkspace));
    assert_eq!(lookup_on(LINUX, &ch('f'), CA), Some(Action::ToggleFullscreen));
}

#[test]
fn linux_has_no_readline_keys() {
    for key in [ch('w'), named(NamedKey::Backspace), named(NamedKey::ArrowLeft)] {
        assert!(!matches!(lookup_on(LINUX, &key, CS), Some(Action::SendText(_))));
    }
}

#[test]
fn linux_shortcut_hints() {
    assert_eq!(keys_for_on(LINUX, Action::NewTab), "ctrl+shift+t");
    assert_eq!(keys_for_on(LINUX, Action::FocusWorkspace(2)), "ctrl+alt+3");
    assert_eq!(keys_for_on(LINUX, Action::FocusWindow(0)), "ctrl+shift+1");
    assert_eq!(keys_for_on(LINUX, Action::CloseTab), "ctrl+shift+alt+q");
}

#[test]
fn hide_is_a_mac_shortcut_only() {
    assert!(!shortcuts_on(LINUX).any(|(_, _, a)| a == Action::Hide));
    assert!(shortcuts_on(MAC).any(|(_, _, a)| a == Action::Hide));
}

#[test]
fn primary_modifier_is_cmd_on_mac_and_ctrl_shift_on_linux() {
    assert!(primary_held_on(MAC, CMD));
    assert!(!primary_held_on(MAC, CS));
    assert!(primary_held_on(LINUX, CS));
    assert!(primary_held_on(LINUX, CSA));
    assert!(!primary_held_on(LINUX, ModifiersState::CONTROL));
    assert!(!primary_held_on(LINUX, CMD));
}

#[test]
fn link_modifier_is_cmd_on_mac_and_ctrl_on_linux() {
    assert!(link_modifier_held_on(MAC, CMD));
    assert!(!link_modifier_held_on(MAC, ModifiersState::CONTROL));
    assert!(link_modifier_held_on(LINUX, ModifiersState::CONTROL));
    assert!(!link_modifier_held_on(LINUX, CMD));
}
