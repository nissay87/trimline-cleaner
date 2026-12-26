//! The tweak catalog. Each entry is a documented Windows setting with a known stock value.
//! Nothing here disables Defender, UAC, SmartScreen, Windows Update or any other protection.

use crate::tweak::{Category, Hive, RegEdit, RegValue, Tweak};
use Category::*;
use Hive::*;

fn dword(hive: Hive, path: &'static str, name: &'static str, apply: u32, default: Option<u32>) -> RegEdit {
    RegEdit { hive, path, name, apply: RegValue::Dword(apply), default: default.map(RegValue::Dword) }
}

fn sz(hive: Hive, path: &'static str, name: &'static str, apply: &str, default: Option<&str>) -> RegEdit {
    RegEdit {
        hive,
        path,
        name,
        apply: RegValue::Sz(apply.to_string()),
        default: default.map(|d| RegValue::Sz(d.to_string())),
    }
}

fn tweak(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    category: Category,
    edits: Vec<RegEdit>,
) -> Tweak {
    let needs_admin = edits.iter().any(|e| e.hive == Hklm);
    Tweak { id, title, description, category, needs_admin, edits }
}

const CDM: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const ADV: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const SYSPROFILE: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";

pub fn all() -> Vec<Tweak> {
    vec![
        // ---- Privacy -------------------------------------------------------------------
        tweak(
            "privacy.advertising-id",
            "Turn off advertising ID",
            "Stops apps from using a per-user ID to profile you for ads.",
            Privacy,
            vec![dword(Hkcu, r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0, Some(1))],
        ),
        tweak(
            "privacy.activity-history",
            "Turn off activity history",
            "Stops Windows recording and uploading which apps and files you open.",
            Privacy,
            vec![
                dword(Hklm, r"SOFTWARE\Policies\Microsoft\Windows\System", "EnableActivityFeed", 0, None),
                dword(Hklm, r"SOFTWARE\Policies\Microsoft\Windows\System", "PublishUserActivities", 0, None),
                dword(Hklm, r"SOFTWARE\Policies\Microsoft\Windows\System", "UploadUserActivities", 0, None),
            ],
        ),
        tweak(
            "privacy.suggested-content",
            "Remove ads and suggestions",
            "Hides suggested apps, tips and promoted content in Settings, Start and the lock screen.",
            Privacy,
            vec![
                dword(Hkcu, CDM, "SubscribedContent-338388Enabled", 0, Some(1)),
                dword(Hkcu, CDM, "SubscribedContent-338389Enabled", 0, Some(1)),
                dword(Hkcu, CDM, "SubscribedContent-353694Enabled", 0, Some(1)),
                dword(Hkcu, CDM, "SubscribedContent-353696Enabled", 0, Some(1)),
                dword(Hkcu, CDM, "SystemPaneSuggestionsEnabled", 0, Some(1)),
                dword(Hkcu, CDM, "SilentInstalledAppsEnabled", 0, Some(1)),
                dword(Hkcu, CDM, "SoftLandingEnabled", 0, Some(1)),
                dword(Hkcu, CDM, "RotatingLockScreenOverlayEnabled", 0, Some(1)),
            ],
        ),
        tweak(
            "privacy.start-web-search",
            "No web results in Start search",
            "Search in Start only looks at your PC, not Bing.",
            Privacy,
            vec![dword(Hkcu, r"Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1, None)],
        ),
        tweak(
            "privacy.location",
            "Turn off location services",
            "Prevents Windows and apps from reading your location. Maps and weather lose auto-location.",
            Privacy,
            vec![dword(Hklm, r"SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors", "DisableLocation", 1, None)],
        ),
        tweak(
            "privacy.clipboard-history",
            "Turn off clipboard history",
            "Disables Win+V history and cross-device clipboard sync.",
            Privacy,
            vec![dword(Hklm, r"SOFTWARE\Policies\Microsoft\Windows\System", "AllowClipboardHistory", 0, None)],
        ),
        tweak(
            "privacy.feedback-prompts",
            "Stop feedback prompts",
            "Windows stops asking you to rate features.",
            Privacy,
            vec![dword(Hkcu, r"Software\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", 0, None)],
        ),
        tweak(
            "privacy.error-reporting",
            "Turn off error reporting",
            "Crash data is no longer sent to Microsoft. Local crash dialogs still work.",
            Privacy,
            vec![dword(Hklm, r"SOFTWARE\Microsoft\Windows\Windows Error Reporting", "Disabled", 1, Some(0))],
        ),
        tweak(
            "privacy.telemetry-min",
            "Lower diagnostic data",
            "Sets diagnostic data to the lowest level your edition honors (Home and Pro keep a basic level).",
            Privacy,
            vec![dword(Hklm, r"SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", 0, None)],
        ),
        // ---- Interface -----------------------------------------------------------------
        tweak(
            "ui.file-extensions",
            "Show file extensions",
            "Always show .exe, .pdf and friends, which helps spot disguised files.",
            Interface,
            vec![dword(Hkcu, ADV, "HideFileExt", 0, Some(1))],
        ),
        tweak(
            "ui.hidden-files",
            "Show hidden files",
            "Shows hidden files and folders in File Explorer.",
            Interface,
            vec![dword(Hkcu, ADV, "Hidden", 1, Some(2))],
        ),
        tweak(
            "ui.taskbar-left",
            "Align taskbar to the left",
            "Windows 11: moves Start and pinned apps to the left edge.",
            Interface,
            vec![dword(Hkcu, ADV, "TaskbarAl", 0, Some(1))],
        ),
        tweak(
            "ui.explorer-this-pc",
            "Open Explorer at This PC",
            "File Explorer opens on drives instead of Home or Quick access.",
            Interface,
            vec![dword(Hkcu, ADV, "LaunchTo", 1, None)],
        ),
        tweak(
            "ui.widgets-off",
            "Turn off Widgets",
            "Removes the Widgets feed and its background process.",
            Interface,
            vec![dword(Hklm, r"SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0, None)],
        ),
        tweak(
            "ui.copilot-off",
            "Turn off Copilot",
            "Hides the Copilot button and turns the feature off for this user.",
            Interface,
            vec![dword(Hkcu, r"Software\Policies\Microsoft\Windows\WindowsCopilot", "TurnOffWindowsCopilot", 1, None)],
        ),
        tweak(
            "ui.menu-delay",
            "Instant menus",
            "Removes the short delay before menus open.",
            Interface,
            vec![sz(Hkcu, r"Control Panel\Desktop", "MenuShowDelay", "0", Some("400"))],
        ),
        tweak(
            "ui.sticky-keys-prompt",
            "Silence the Sticky Keys popup",
            "Pressing Shift five times no longer opens the Sticky Keys dialog.",
            Interface,
            vec![sz(Hkcu, r"Control Panel\Accessibility\StickyKeys", "Flags", "506", Some("510"))],
        ),
        // ---- Performance ---------------------------------------------------------------
        tweak(
            "perf.background-apps",
            "Stop apps running in the background",
            "Store apps no longer run when you are not using them.",
            Performance,
            vec![dword(
                Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
                "GlobalUserDisabled",
                1,
                Some(0),
            )],
        ),
        tweak(
            "perf.startup-delay",
            "Skip the startup app delay",
            "Startup apps launch right away instead of waiting for the desktop to settle.",
            Performance,
            vec![dword(
                Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize",
                "StartupDelayInMSec",
                0,
                None,
            )],
        ),
        tweak(
            "perf.fast-startup-off",
            "Turn off Fast Startup",
            "Makes Shut down a true shutdown. Fixes odd driver and update behavior; boots slightly slower.",
            Performance,
            vec![dword(
                Hklm,
                r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
                "HiberbootEnabled",
                0,
                Some(1),
            )],
        ),
        tweak(
            "perf.edge-background",
            "Stop Edge running in the background",
            "Edge no longer preloads at sign-in or stays running after you close it.",
            Performance,
            vec![
                dword(Hklm, r"SOFTWARE\Policies\Microsoft\Edge", "StartupBoostEnabled", 0, None),
                dword(Hklm, r"SOFTWARE\Policies\Microsoft\Edge", "BackgroundModeEnabled", 0, None),
            ],
        ),
        // ---- Gaming --------------------------------------------------------------------
        tweak(
            "gaming.game-dvr",
            "Turn off Game DVR capture",
            "Stops background game recording, which can cost frames.",
            Gaming,
            vec![
                dword(Hkcu, r"System\GameConfigStore", "GameDVR_Enabled", 0, Some(1)),
                dword(Hklm, r"SOFTWARE\Policies\Microsoft\Windows\GameDVR", "AllowGameDVR", 0, None),
            ],
        ),
        tweak(
            "gaming.mouse-accel",
            "Turn off mouse acceleration",
            "Pointer speed matches your hand speed, useful for aiming. Sign out to take effect.",
            Gaming,
            vec![
                sz(Hkcu, r"Control Panel\Mouse", "MouseSpeed", "0", Some("1")),
                sz(Hkcu, r"Control Panel\Mouse", "MouseThreshold1", "0", Some("6")),
                sz(Hkcu, r"Control Panel\Mouse", "MouseThreshold2", "0", Some("10")),
            ],
        ),
        tweak(
            "gaming.network-throttling",
            "Remove network throttling",
            "Lifts the multimedia network throttle and favors foreground work.",
            Gaming,
            vec![
                dword(Hklm, SYSPROFILE, "NetworkThrottlingIndex", 0xffff_ffff, Some(10)),
                dword(Hklm, SYSPROFILE, "SystemResponsiveness", 0, Some(20)),
            ],
        ),
        tweak(
            "gaming.games-priority",
            "Raise game scheduling priority",
            "Gives games a higher CPU and GPU scheduling class.",
            Gaming,
            vec![
                dword(
                    Hklm,
                    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games",
                    "GPU Priority",
                    8,
                    Some(8),
                ),
                dword(
                    Hklm,
                    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games",
                    "Priority",
                    6,
                    Some(2),
                ),
                sz(
                    Hklm,
                    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games",
                    "Scheduling Category",
                    "High",
                    Some("Medium"),
                ),
            ],
        ),
    ]
}

pub fn find(id: &str) -> Option<Tweak> {
    all().into_iter().find(|t| t.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_and_edits_nonempty() {
        let all = all();
        let ids: HashSet<_> = all.iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), all.len(), "duplicate tweak id");
        assert!(all.iter().all(|t| !t.edits.is_empty()));
    }

    #[test]
    fn needs_admin_matches_hive() {
        for t in all() {
            assert_eq!(t.needs_admin, t.needs_admin_computed(), "{}", t.id);
        }
    }

    #[test]
    fn no_security_features_are_touched() {
        let banned = ["defender", "smartscreen", "enablelua", "windowsupdate", "tamper"];
        for t in all() {
            for e in &t.edits {
                let hay = format!("{}\\{}", e.path, e.name).to_ascii_lowercase();
                assert!(!banned.iter().any(|b| hay.contains(b)), "{} touches {hay}", t.id);
            }
        }
    }
}
