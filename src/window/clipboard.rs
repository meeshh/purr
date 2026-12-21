//! The system clipboard.

/// The system clipboard, which can fail to open in odd sessions.
pub struct Clipboard(Option<arboard::Clipboard>);

impl Clipboard {
    pub fn new() -> Self {
        Clipboard(arboard::Clipboard::new().ok())
    }
    pub fn get(&mut self) -> Option<String> {
        self.0.as_mut()?.get_text().ok()
    }
    pub fn set(&mut self, text: String) {
        if let Some(c) = self.0.as_mut() {
            let _ = c.set_text(text);
        }
    }
}
