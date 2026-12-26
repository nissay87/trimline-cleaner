//! Power plans via `powercfg`.

use crate::error::{Error, Result};
use std::process::Command;

pub const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const POWER_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
pub const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
pub const ULTIMATE_TEMPLATE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub guid: String,
    pub name: String,
    pub active: bool,
}

/// Parse `powercfg /list` output. Lines look like:
/// `Power Scheme GUID: 381b4222-...  (Balanced) *`
pub fn parse_list(text: &str) -> Vec<Plan> {
    text.lines()
        .filter_map(|line| {
            let rest = line.split_once("GUID:")?.1.trim();
            let (guid, tail) = rest.split_once(char::is_whitespace)?;
            if !is_guid(guid) {
                return None;
            }
            let open = tail.find('(')?;
            let close = tail.rfind(')')?;
            if close <= open {
                return None;
            }
            Some(Plan {
                guid: guid.to_ascii_lowercase(),
                name: tail[open + 1..close].to_string(),
                active: tail[close..].contains('*'),
            })
        })
        .collect()
}

pub fn is_guid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    let lens = [8, 4, 4, 4, 12];
    parts.len() == 5 && parts.iter().zip(lens).all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

pub(crate) fn powercfg(args: &[&str]) -> Result<String> {
    if !cfg!(windows) {
        return Err(Error::new("power plans are only available on Windows"));
    }
    let out = Command::new("powercfg").args(args).output()?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(Error::new(String::from_utf8_lossy(&out.stderr).trim().to_string()))
    }
}

pub fn list() -> Result<Vec<Plan>> {
    Ok(parse_list(&powercfg(&["/list"])?))
}

pub fn set_active(guid: &str) -> Result<()> {
    if !is_guid(guid) {
        return Err(Error::new("not a valid power plan GUID"));
    }
    powercfg(&["/setactive", guid]).map(|_| ())
}

/// Ultimate Performance is hidden on many editions until duplicated. Returns the new plan's GUID.
pub fn add_ultimate() -> Result<String> {
    let out = powercfg(&["-duplicatescheme", ULTIMATE_TEMPLATE])?;
    parse_list(&out)
        .into_iter()
        .next()
        .map(|p| p.guid)
        .ok_or_else(|| Error::new("powercfg did not report the new plan"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Existing Power Schemes (* Active)\n-----------------------------------\n\
Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced) *\n\
Power Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (High performance)\n";

    #[test]
    fn parses_plans_and_active_flag() {
        let plans = parse_list(SAMPLE);
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].name, "Balanced");
        assert!(plans[0].active);
        assert!(!plans[1].active);
        assert_eq!(plans[1].guid, HIGH_PERFORMANCE);
    }

    #[test]
    fn guid_validation() {
        assert!(is_guid(BALANCED));
        assert!(!is_guid("nope"));
        assert!(!is_guid("381b4222-f694-41f0-9685-ff5bb260df2e; calc"));
        assert!(set_active("x; calc").is_err());
    }
}
