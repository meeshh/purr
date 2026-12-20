//! Secure keyboard entry: while a pane asks for a password, the system keeps other apps from
//! reading keystrokes through event taps. The enable/disable calls are reference-counted by the
//! system, so `SecureInput` keeps them balanced.

/// Whether a PTY's local modes look like a password prompt: canonical input with echo off, as
/// `sudo`, `ssh` and `gpg` set them.
pub fn at_password_prompt(lflag: libc::tcflag_t) -> bool {
    lflag & libc::ECHO == 0 && lflag & libc::ICANON != 0
}

/// Secure input is wanted while purr is the active app and either the setting is on or a pane is
/// at a password prompt.
/// `reasons` is `[always, prompt]`.
pub fn wanted(app_active: bool, reasons: [bool; 2]) -> bool {
    app_active && (reasons[0] || reasons[1])
}

/// The system calls behind secure input.
pub trait Backend {
    fn enable(&mut self);
    fn disable(&mut self);
}

/// Secure input on or off, calling the backend only when that changes.
pub struct SecureInput<B: Backend> {
    backend: B,
    on: bool,
}

impl<B: Backend> SecureInput<B> {
    pub fn new(backend: B) -> Self {
        Self { backend, on: false }
    }

    pub fn set(&mut self, want: bool) {
        if want == self.on {
            return;
        }
        if want {
            self.backend.enable();
        } else {
            self.backend.disable();
        }
        self.on = want;
    }

    pub fn is_on(&self) -> bool {
        self.on
    }
}

impl<B: Backend> Drop for SecureInput<B> {
    fn drop(&mut self) {
        self.set(false);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    #[derive(Default)]
    struct Counting {
        enabled: Rc<Cell<i32>>,
        disabled: Rc<Cell<i32>>,
    }

    impl Backend for Counting {
        fn enable(&mut self) {
            self.enabled.set(self.enabled.get() + 1);
        }
        fn disable(&mut self) {
            self.disabled.set(self.disabled.get() + 1);
        }
    }

    fn counting() -> (SecureInput<Counting>, Rc<Cell<i32>>, Rc<Cell<i32>>) {
        let backend = Counting::default();
        let (e, d) = (backend.enabled.clone(), backend.disabled.clone());
        (SecureInput::new(backend), e, d)
    }

    #[test]
    fn password_prompt_is_canonical_without_echo() {
        assert!(!at_password_prompt(libc::ECHO | libc::ICANON));
        assert!(at_password_prompt(libc::ICANON));
        assert!(!at_password_prompt(0));
        assert!(!at_password_prompt(libc::ECHO));
    }

    #[test]
    fn wanted_needs_the_app_active() {
        assert!(!wanted(false, [true, true]));
        assert!(wanted(true, [true, false]));
        assert!(wanted(true, [false, true]));
        assert!(!wanted(true, [false, false]));
    }

    #[test]
    fn repeated_set_enables_once() {
        let (mut s, e, d) = counting();
        s.set(true);
        s.set(true);
        assert!(s.is_on());
        assert_eq!((e.get(), d.get()), (1, 0));
        s.set(false);
        s.set(false);
        assert!(!s.is_on());
        assert_eq!((e.get(), d.get()), (1, 1));
    }

    #[test]
    fn counts_balance_after_any_sequence_ending_off() {
        let (mut s, e, d) = counting();
        for want in [true, false, false, true, true, false, true, false] {
            s.set(want);
        }
        assert_eq!(e.get(), d.get());
    }

    #[test]
    fn dropping_while_on_disables() {
        let (mut s, e, d) = counting();
        s.set(true);
        drop(s);
        assert_eq!((e.get(), d.get()), (1, 1));
    }
}
