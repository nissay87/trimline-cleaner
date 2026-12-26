use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Hive {
    Hklm,
    Hkcu,
}

impl fmt::Display for Hive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Hive::Hklm => "HKLM",
            Hive::Hkcu => "HKCU",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegValue {
    Dword(u32),
    Sz(String),
}

impl fmt::Display for RegValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegValue::Dword(v) => write!(f, "{v} (dword)"),
            RegValue::Sz(s) => write!(f, "\"{s}\""),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Category {
    Privacy,
    Interface,
    Performance,
    Gaming,
    System,
}

impl Category {
    pub const ALL: [Category; 5] =
        [Category::Privacy, Category::Interface, Category::Performance, Category::Gaming, Category::System];

    pub fn label(self) -> &'static str {
        match self {
            Category::Privacy => "Privacy",
            Category::Interface => "Interface",
            Category::Performance => "Performance",
            Category::Gaming => "Gaming",
            Category::System => "System",
        }
    }
}

/// One registry value a tweak controls.
#[derive(Clone, Debug)]
pub struct RegEdit {
    pub hive: Hive,
    pub path: &'static str,
    pub name: &'static str,
    /// Value written when the tweak is applied.
    pub apply: RegValue,
    /// Windows' stock value, used to revert when no journal entry exists.
    /// `None` means the value is absent by default (revert deletes it).
    pub default: Option<RegValue>,
}

#[derive(Clone, Debug)]
pub struct Tweak {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub category: Category,
    /// True when any edit targets HKLM and therefore needs an elevated process.
    pub needs_admin: bool,
    pub edits: Vec<RegEdit>,
}

impl Tweak {
    pub fn needs_admin_computed(&self) -> bool {
        self.edits.iter().any(|e| e.hive == Hive::Hklm)
    }
}

/// Where a tweak currently stands on this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TweakState {
    Applied,
    NotApplied,
    /// Some, but not all, of the tweak's values match.
    Partial,
}
