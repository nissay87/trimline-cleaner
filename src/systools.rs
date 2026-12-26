//! One-click maintenance commands. Each is a fixed, official Windows command: nothing here
//! is built from user input. Windows only; elsewhere `run` returns an error.

use crate::error::{Error, Result};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct Tool {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub program: &'static str,
    pub args: &'static [&'static str],
    pub needs_admin: bool,
    pub caution: Option<&'static str>,
}

pub fn all() -> Vec<Tool> {
    vec![
        Tool {
            id: "component-cleanup",
            title: "Clean up Windows components",
            description: "Removes superseded versions of Windows components from the WinSxS store (DISM).",
            program: "dism",
            args: &["/Online", "/Cleanup-Image", "/StartComponentCleanup"],
            needs_admin: true,
            caution: Some("Can take several minutes. Do not interrupt it."),
        },
        Tool {
            id: "hibernate-off",
            title: "Turn off hibernation",
            description: "Deletes hiberfil.sys, which is often several GB.",
            program: "powercfg",
            args: &["/hibernate", "off"],
            needs_admin: true,
            caution: Some("Also turns off Fast Startup and hibernate-from-sleep."),
        },
        Tool {
            id: "hibernate-on",
            title: "Turn on hibernation",
            description: "Recreates hiberfil.sys and re-enables hibernation.",
            program: "powercfg",
            args: &["/hibernate", "on"],
            needs_admin: true,
            caution: None,
        },
        Tool {
            id: "empty-recycle-bin",
            title: "Empty the Recycle Bin",
            description: "Empties the Recycle Bin on every drive.",
            program: "powershell",
            args: &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Clear-RecycleBin -Force -ErrorAction SilentlyContinue",
            ],
            needs_admin: false,
            caution: Some("Permanent: files in the Recycle Bin cannot be restored afterwards."),
        },
    ]
}

pub fn find(id: &str) -> Option<Tool> {
    all().into_iter().find(|t| t.id == id)
}

/// The exact command line, for previews.
pub fn preview(tool: &Tool) -> String {
    let args: Vec<String> =
        tool.args.iter().map(|a| if a.contains(' ') { format!("\"{a}\"") } else { (*a).to_string() }).collect();
    format!("{} {}", tool.program, args.join(" "))
}

pub fn run(tool: &Tool) -> Result<String> {
    if !cfg!(windows) {
        return Err(Error::new("system tools are only available on Windows"));
    }
    let out = Command::new(tool.program).args(tool.args).output()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        Ok(text)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(Error::new(if err.is_empty() { text } else { err }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_unique_and_commands_are_fixed_programs() {
        let tools = all();
        let ids: std::collections::HashSet<_> = tools.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), tools.len());
        for t in &tools {
            assert!(["dism", "powercfg", "powershell"].contains(&t.program), "{}", t.id);
        }
    }

    #[test]
    fn preview_quotes_args_with_spaces() {
        let p = preview(&find("empty-recycle-bin").unwrap());
        assert!(p.starts_with("powershell -NoProfile"));
        assert!(p.contains("\"Clear-RecycleBin -Force -ErrorAction SilentlyContinue\""));
    }

    #[test]
    fn not_runnable_off_windows() {
        if !cfg!(windows) {
            assert!(run(&find("hibernate-off").unwrap()).is_err());
        }
    }
}
