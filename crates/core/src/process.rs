//! Helpers for spawning helper processes without flashing console windows on Windows.

use std::process::Command;

/// Hide the console window for a spawned process (Windows: `CREATE_NO_WINDOW`).
/// On Unix this is a no-op.
pub fn hide_console_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_console_window_returns_command() {
        let mut cmd = Command::new("does-not-exist");
        let returned = hide_console_window(&mut cmd);
        assert!(std::ptr::eq(returned as *const Command, &cmd as *const Command));
    }
}
