//! Removal of preinstalled Store apps. Curated list; the Store, Edge and system components
//! are deliberately not included.

use crate::error::{Error, Result};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct Package {
    /// AppX package name (not the display name).
    pub id: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    /// True when removal can break something people rely on; shown with a warning.
    pub caution: Option<&'static str>,
}

const fn p(id: &'static str, title: &'static str, group: &'static str) -> Package {
    Package { id, title, group, caution: None }
}

pub fn catalog() -> Vec<Package> {
    vec![
        p("Microsoft.BingNews", "News", "Content"),
        p("Microsoft.BingWeather", "Weather", "Content"),
        p("Microsoft.WindowsMaps", "Maps", "Content"),
        p("Microsoft.GetHelp", "Get Help", "Support"),
        p("Microsoft.Getstarted", "Tips", "Support"),
        p("Microsoft.WindowsFeedbackHub", "Feedback Hub", "Support"),
        p("MicrosoftCorporationII.QuickAssist", "Quick Assist", "Support"),
        p("Microsoft.MicrosoftSolitaireCollection", "Solitaire Collection", "Games"),
        p("Microsoft.MicrosoftOfficeHub", "Microsoft 365 hub", "Productivity"),
        p("Microsoft.MicrosoftStickyNotes", "Sticky Notes", "Productivity"),
        p("Microsoft.Todos", "To Do", "Productivity"),
        p("Microsoft.PowerAutomateDesktop", "Power Automate", "Productivity"),
        p("Microsoft.People", "People", "Communication"),
        p("Microsoft.SkypeApp", "Skype", "Communication"),
        p("Microsoft.YourPhone", "Phone Link", "Communication"),
        p("Microsoft.OutlookForWindows", "Outlook (new)", "Communication"),
        p("microsoft.windowscommunicationsapps", "Mail and Calendar", "Communication"),
        p("Microsoft.ZuneMusic", "Media Player (Groove)", "Media"),
        p("Microsoft.ZuneVideo", "Movies and TV", "Media"),
        p("Clipchamp.Clipchamp", "Clipchamp", "Media"),
        p("Microsoft.Microsoft3DViewer", "3D Viewer", "Media"),
        p("Microsoft.MixedReality.Portal", "Mixed Reality Portal", "Media"),
        p("Microsoft.Copilot", "Copilot app", "AI"),
        Package {
            id: "Microsoft.XboxGamingOverlay",
            title: "Xbox Game Bar",
            group: "Gaming",
            caution: Some("Needed for Win+G capture and some Game Pass features."),
        },
        Package {
            id: "Microsoft.GamingApp",
            title: "Xbox app",
            group: "Gaming",
            caution: Some("Needed to install and launch Game Pass titles."),
        },
    ]
}

/// Package names go into a PowerShell command, so only plain package-name characters are allowed.
pub fn validate_id(id: &str) -> Result<()> {
    if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-') {
        Ok(())
    } else {
        Err(Error::new(format!("refusing unsafe package name: {id:?}")))
    }
}

/// How risky removing a package is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    /// In the curated list with no known side effects.
    Safe,
    /// In the curated list, but something people rely on may stop working.
    Caution,
    /// Installed, but not in the curated list. Trimline has no opinion on it.
    Unknown,
    /// Part of Windows itself. Trimline refuses to remove these.
    Protected,
}

impl Risk {
    pub fn label(self) -> &'static str {
        match self {
            Risk::Safe => "Safe",
            Risk::Caution => "Caution",
            Risk::Unknown => "Unknown",
            Risk::Protected => "Protected",
        }
    }
}

/// Name prefixes of packages Windows needs to run. Never removed, whatever the caller asks.
const PROTECTED_PREFIXES: &[&str] = &[
    "microsoft.windowsstore",
    "microsoft.storepurchaseapp",
    "microsoft.desktopappinstaller",
    "microsoft.microsoftedge",
    "microsoft.windows.",
    "microsoftwindows.",
    "microsoft.vclibs",
    "microsoft.net.",
    "microsoft.ui.xaml",
    "microsoft.windowsappruntime",
    "microsoft.secHealthui",
    "microsoft.lockapp",
    "microsoft.accountscontrol",
    "microsoft.aad.",
    "windows.",
    "c5e2524a-ea46-4f67-841f-6a9465d9d515",
    "1527c705-839a-4832-9118-54d4bd6a0c89",
];

pub fn is_protected(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    PROTECTED_PREFIXES.iter().any(|p| lower.starts_with(&p.to_ascii_lowercase()))
}

pub fn risk_of(id: &str) -> Risk {
    if is_protected(id) {
        return Risk::Protected;
    }
    match catalog().iter().find(|p| p.id.eq_ignore_ascii_case(id)) {
        Some(p) if p.caution.is_some() => Risk::Caution,
        Some(_) => Risk::Safe,
        None => Risk::Unknown,
    }
}

/// How far a removal goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Removes the app for the current user only. The package stays staged on disk,
    /// so it can be brought back with [`restore`]. This is the default.
    CurrentUser,
    /// Removes it for every user and de-provisions it so new accounts do not get it.
    /// The files are deleted, so [`restore`] cannot bring it back: reinstall from the Store.
    AllUsers,
}

fn refuse_protected(id: &str) -> Result<()> {
    if is_protected(id) { Err(Error::new(format!("{id} is part of Windows and will not be removed"))) } else { Ok(()) }
}

/// The exact PowerShell script that removal would run, for previews.
pub fn script_for(id: &str, scope: Scope) -> Result<String> {
    validate_id(id)?;
    refuse_protected(id)?;
    Ok(match scope {
        Scope::CurrentUser => format!("Get-AppxPackage -Name '{id}' | Remove-AppxPackage"),
        Scope::AllUsers => format!(
            "Get-AppxPackage -AllUsers -Name '{id}' | Remove-AppxPackage -AllUsers; \
             Get-AppxProvisionedPackage -Online | Where-Object DisplayName -eq '{id}' | \
             Remove-AppxProvisionedPackage -Online | Out-Null"
        ),
    })
}

/// The exact PowerShell script that restore would run.
/// It re-registers a package whose files are still on disk.
pub fn restore_script_for(id: &str) -> Result<String> {
    validate_id(id)?;
    Ok(format!(
        "$pk = Get-AppxPackage -AllUsers -Name '{id}'; \
         if (-not $pk) {{ Write-Error 'The files for {id} are gone (it was removed for all users). Reinstall it from the Microsoft Store.'; exit 1 }}; \
         foreach ($p in $pk) {{ Add-AppxPackage -DisableDevelopmentMode -Register \"$($p.InstallLocation)\\AppxManifest.xml\" }}"
    ))
}

/// Script that lists the package names installed on this PC.
pub const LIST_INSTALLED_SCRIPT: &str =
    "Get-AppxPackage -AllUsers | Select-Object -ExpandProperty Name | Sort-Object -Unique";

/// Parse the output of [`LIST_INSTALLED_SCRIPT`]. Lines that are not plain package names
/// (warnings, blank lines) are dropped, so nothing odd can reach a later command.
pub fn parse_installed(text: &str) -> Vec<String> {
    let mut v: Vec<String> =
        text.lines().map(str::trim).filter(|l| validate_id(l).is_ok()).map(str::to_string).collect();
    v.sort_by_key(|s| s.to_ascii_lowercase());
    v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    v
}

fn powershell(script: &str) -> Result<String> {
    if !cfg!(windows) {
        return Err(Error::new("app removal and restore are only available on Windows"));
    }
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .output()?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(Error::new(String::from_utf8_lossy(&out.stderr).trim().to_string()))
    }
}

/// Remove one package. Windows only; elsewhere returns an error so nothing pretends to run.
pub fn remove(id: &str, scope: Scope) -> Result<()> {
    let script = script_for(id, scope)?;
    powershell(&script).map(|_| ())
}

/// Bring back a package removed for the current user.
pub fn restore(id: &str) -> Result<()> {
    let script = restore_script_for(id)?;
    powershell(&script).map(|_| ())
}

/// Everything installed, with a risk label for each, most cautious first.
pub fn installed() -> Result<Vec<(String, Risk)>> {
    let names = parse_installed(&powershell(LIST_INSTALLED_SCRIPT)?);
    let mut v: Vec<(String, Risk)> = names
        .into_iter()
        .map(|n| {
            let r = risk_of(&n);
            (n, r)
        })
        .collect();
    v.sort_by_key(|(n, r)| (std::cmp::Reverse(*r as u8), n.to_ascii_lowercase()));
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_ids_are_safe_and_unique() {
        let c = catalog();
        let mut seen = std::collections::HashSet::new();
        for pkg in &c {
            validate_id(pkg.id).unwrap();
            assert!(seen.insert(pkg.id), "duplicate {}", pkg.id);
        }
    }

    #[test]
    fn rejects_injection() {
        assert!(validate_id("Foo'; Remove-Item C:\\ -Recurse; '").is_err());
        assert!(validate_id("").is_err());
        assert!(script_for("a b", Scope::CurrentUser).is_err());
        assert!(restore_script_for("a'; calc; '").is_err());
    }

    #[test]
    fn default_scope_keeps_the_package_on_disk() {
        let s = script_for("Microsoft.BingNews", Scope::CurrentUser).unwrap();
        assert!(!s.contains("-AllUsers") && !s.contains("Provisioned"), "{s}");
        let all = script_for("Microsoft.BingNews", Scope::AllUsers).unwrap();
        assert!(all.contains("-AllUsers") && all.contains("Remove-AppxProvisionedPackage"));
    }

    #[test]
    fn restore_script_registers_the_manifest_and_has_balanced_braces() {
        let s = restore_script_for("Microsoft.BingNews").unwrap();
        assert!(s.contains("Add-AppxPackage -DisableDevelopmentMode -Register"));
        assert!(s.contains("AppxManifest.xml"));
        assert_eq!(s.matches('{').count(), s.matches('}').count(), "{s}");
        assert!(!s.contains("{{") && !s.contains("}}"), "format escapes leaked: {s}");
    }

    #[test]
    fn windows_components_are_protected_and_refused() {
        for id in [
            "Microsoft.WindowsStore",
            "Microsoft.MicrosoftEdge.Stable",
            "Microsoft.Windows.ShellExperienceHost",
            "MicrosoftWindows.Client.CBS",
            "Microsoft.VCLibs.140.00",
            "Microsoft.UI.Xaml.2.8",
            "Microsoft.SecHealthUI",
            "Microsoft.DesktopAppInstaller",
        ] {
            assert_eq!(risk_of(id), Risk::Protected, "{id}");
            assert!(script_for(id, Scope::AllUsers).is_err(), "{id} must be refused");
        }
    }

    #[test]
    fn risk_levels() {
        assert_eq!(risk_of("Microsoft.BingNews"), Risk::Safe);
        assert_eq!(risk_of("microsoft.bingnews"), Risk::Safe);
        assert_eq!(risk_of("Microsoft.GamingApp"), Risk::Caution);
        assert_eq!(risk_of("SomeVendor.RandomApp"), Risk::Unknown);
    }

    #[test]
    fn every_catalog_entry_is_removable() {
        for p in catalog() {
            assert!(!is_protected(p.id), "{} is in the catalog but protected", p.id);
        }
    }

    #[test]
    fn parses_installed_list_and_drops_noise() {
        let out = "Microsoft.BingNews\r\n\r\nWARNING: something\r\nClipchamp.Clipchamp\nMicrosoft.BingNews\n";
        assert_eq!(parse_installed(out), vec!["Clipchamp.Clipchamp", "Microsoft.BingNews"]);
    }

    #[test]
    fn store_and_edge_are_not_removable() {
        for pkg in catalog() {
            let id = pkg.id.to_ascii_lowercase();
            assert!(!id.contains("windowsstore") && !id.contains("edge"), "{}", pkg.id);
        }
    }
}
