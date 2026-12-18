//! Alert sounds from the freedesktop sound theme.

use std::process::{Command, Stdio};

/// The theme sound that stands in for a macOS sound name.
fn theme_name(name: &str) -> &'static str {
    match name {
        "Glass" => "message-new-instant",
        "Pop" => "complete",
        "Basso" => "dialog-error",
        _ => "bell",
    }
}

/// Plays the sound with `canberra-gtk-play`, or `paplay` when that is missing or fails. Silent otherwise.
pub fn play_sound(name: &str) {
    let theme = theme_name(name);
    std::thread::spawn(move || {
        if run(Command::new("canberra-gtk-play").args(["-i", theme])) {
            return;
        }
        let file = format!("/usr/share/sounds/freedesktop/stereo/{theme}.oga");
        run(Command::new("paplay").arg(file));
    });
}

/// Runs `command` silently and waits; true when it exits successfully.
fn run(command: &mut Command) -> bool {
    command.stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::theme_name;

    #[test]
    fn macos_names_map_to_theme_sounds() {
        assert_eq!(theme_name("Glass"), "message-new-instant");
        assert_eq!(theme_name("Pop"), "complete");
        assert_eq!(theme_name("Basso"), "dialog-error");
        assert_eq!(theme_name("Anything"), "bell");
    }
}
