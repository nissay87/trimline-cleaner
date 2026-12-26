//! Named cleaning rules. Each rule is a list of path templates that point at *cache, temp,
//! log or crash* locations only. Nothing here touches cookies, history, saved passwords,
//! bookmarks, local storage or any other user data (a test enforces that).

use crate::audit::Audit;
use crate::cleanup::{self, CleanResult, Options, Scan};
use crate::glob::{Env, expand_template};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RuleCategory {
    Windows,
    Browsers,
    Gpu,
    DevTools,
    Apps,
}

impl RuleCategory {
    pub const ALL: [RuleCategory; 5] =
        [RuleCategory::Windows, RuleCategory::Browsers, RuleCategory::Gpu, RuleCategory::DevTools, RuleCategory::Apps];

    pub fn label(self) -> &'static str {
        match self {
            RuleCategory::Windows => "Windows",
            RuleCategory::Browsers => "Browsers",
            RuleCategory::Gpu => "GPU shader caches",
            RuleCategory::DevTools => "Developer caches",
            RuleCategory::Apps => "App caches",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub id: &'static str,
    pub name: &'static str,
    pub category: RuleCategory,
    pub paths: &'static [&'static str],
    /// Only files whose name matches this wildcard are touched.
    pub file_filter: Option<&'static str>,
    /// Included when no rule is named explicitly (CLI default, scheduled runs).
    pub default_on: bool,
    pub needs_admin: bool,
    pub caution: Option<&'static str>,
}

impl Rule {
    fn new(id: &'static str, name: &'static str, category: RuleCategory, paths: &'static [&'static str]) -> Self {
        Rule { id, name, category, paths, file_filter: None, default_on: true, needs_admin: false, caution: None }
    }
    fn filter(mut self, f: &'static str) -> Self {
        self.file_filter = Some(f);
        self
    }
    fn opt_in(mut self) -> Self {
        self.default_on = false;
        self
    }
    fn admin(mut self) -> Self {
        self.needs_admin = true;
        self
    }
    fn caution(mut self, c: &'static str) -> Self {
        self.caution = Some(c);
        self
    }
}

const BROWSER_NOTE: &str = "Close the browser first. Pages load slower once while the cache refills. Cookies, history and passwords are not touched.";
const SHADER_NOTE: &str = "Games and apps rebuild shaders on next launch, so expect one brief stutter.";
const REFILL_NOTE: &str = "Packages are downloaded again the next time they are needed.";

pub fn all() -> Vec<Rule> {
    use RuleCategory::*;
    vec![
        // ---- Windows ----------------------------------------------------------------
        Rule::new("win.user-temp", "User temp files", Windows, &["%TEMP%"]),
        Rule::new("win.system-temp", "System temp files", Windows, &["%WINDIR%\\Temp"]).admin(),
        Rule::new("win.inet-cache", "Internet cache (Windows)", Windows, &["%LOCALAPPDATA%\\Microsoft\\Windows\\INetCache"]),
        Rule::new("win.thumbnails", "Thumbnail cache", Windows, &["%LOCALAPPDATA%\\Microsoft\\Windows\\Explorer"])
            .filter("thumbcache_*.db")
            .caution("Explorer rebuilds thumbnails as you browse folders. Files in use are skipped."),
        Rule::new(
            "win.error-reports",
            "Error report archives",
            Windows,
            &[
                "%LOCALAPPDATA%\\Microsoft\\Windows\\WER\\ReportArchive",
                "%LOCALAPPDATA%\\Microsoft\\Windows\\WER\\ReportQueue",
                "%PROGRAMDATA%\\Microsoft\\Windows\\WER\\ReportArchive",
                "%PROGRAMDATA%\\Microsoft\\Windows\\WER\\ReportQueue",
            ],
        ),
        Rule::new("win.crash-dumps", "Crash dumps", Windows, &["%LOCALAPPDATA%\\CrashDumps", "%WINDIR%\\Minidump"]),
        Rule::new(
            "win.delivery-optimization",
            "Delivery Optimization cache",
            Windows,
            &["%WINDIR%\\ServiceProfiles\\NetworkService\\AppData\\Local\\Microsoft\\Windows\\DeliveryOptimization\\Cache"],
        )
        .admin(),
        // ---- Browsers (cache directories only) ---------------------------------------
        Rule::new(
            "browser.chrome",
            "Google Chrome cache",
            Browsers,
            &[
                "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\Cache",
                "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\Code Cache",
                "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\*\\GPUCache",
            ],
        )
        .caution(BROWSER_NOTE),
        Rule::new(
            "browser.edge",
            "Microsoft Edge cache",
            Browsers,
            &[
                "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\Cache",
                "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\Code Cache",
                "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\*\\GPUCache",
            ],
        )
        .caution(BROWSER_NOTE),
        Rule::new(
            "browser.brave",
            "Brave cache",
            Browsers,
            &[
                "%LOCALAPPDATA%\\BraveSoftware\\Brave-Browser\\User Data\\*\\Cache",
                "%LOCALAPPDATA%\\BraveSoftware\\Brave-Browser\\User Data\\*\\Code Cache",
                "%LOCALAPPDATA%\\BraveSoftware\\Brave-Browser\\User Data\\*\\GPUCache",
            ],
        )
        .caution(BROWSER_NOTE),
        Rule::new("browser.firefox", "Firefox cache", Browsers, &["%LOCALAPPDATA%\\Mozilla\\Firefox\\Profiles\\*\\cache2"])
            .caution(BROWSER_NOTE),
        // ---- GPU shader caches (opt-in) ----------------------------------------------
        Rule::new("gpu.nvidia", "NVIDIA shader cache", Gpu, &["%LOCALAPPDATA%\\NVIDIA\\DXCache", "%LOCALAPPDATA%\\NVIDIA\\GLCache"])
            .opt_in()
            .caution(SHADER_NOTE),
        Rule::new("gpu.d3d", "DirectX shader cache", Gpu, &["%LOCALAPPDATA%\\D3DSCache"]).opt_in().caution(SHADER_NOTE),
        Rule::new("gpu.amd", "AMD shader cache", Gpu, &["%LOCALAPPDATA%\\AMD\\DxCache"]).opt_in().caution(SHADER_NOTE),
        // ---- Developer caches (opt-in) -----------------------------------------------
        Rule::new("dev.npm", "npm cache", DevTools, &["%LOCALAPPDATA%\\npm-cache"]).opt_in().caution(REFILL_NOTE),
        Rule::new("dev.pip", "pip cache", DevTools, &["%LOCALAPPDATA%\\pip\\Cache"]).opt_in().caution(REFILL_NOTE),
        Rule::new("dev.yarn", "Yarn cache", DevTools, &["%LOCALAPPDATA%\\Yarn\\Cache"]).opt_in().caution(REFILL_NOTE),
        Rule::new("dev.nuget", "NuGet HTTP cache", DevTools, &["%LOCALAPPDATA%\\NuGet\\v3-cache"]).opt_in().caution(REFILL_NOTE),
        // ---- App caches --------------------------------------------------------------
        Rule::new(
            "app.vscode",
            "Visual Studio Code cache",
            Apps,
            &[
                "%APPDATA%\\Code\\Cache",
                "%APPDATA%\\Code\\CachedData",
                "%APPDATA%\\Code\\Code Cache",
                "%APPDATA%\\Code\\GPUCache",
            ],
        ),
        Rule::new(
            "app.discord",
            "Discord cache",
            Apps,
            &["%APPDATA%\\discord\\Cache", "%APPDATA%\\discord\\Code Cache", "%APPDATA%\\discord\\GPUCache"],
        ),
        Rule::new(
            "app.slack",
            "Slack cache",
            Apps,
            &["%APPDATA%\\Slack\\Cache", "%APPDATA%\\Slack\\Code Cache", "%APPDATA%\\Slack\\GPUCache"],
        ),
    ]
}

pub fn find(id: &str) -> Option<Rule> {
    all().into_iter().find(|r| r.id == id)
}

impl RuleCategory {
    pub fn parse(s: &str) -> Option<RuleCategory> {
        match s.to_ascii_lowercase().as_str() {
            "windows" => Some(RuleCategory::Windows),
            "browsers" | "browser" => Some(RuleCategory::Browsers),
            "gpu" => Some(RuleCategory::Gpu),
            "dev" | "devtools" => Some(RuleCategory::DevTools),
            "apps" | "app" => Some(RuleCategory::Apps),
            _ => None,
        }
    }
}

/// Pick rules by explicit id, or by category, or (with neither) every default-on rule.
/// Opt-in rules (shader and developer caches) are only included by id or with `include_opt_in`.
pub fn select(ids: &[String], categories: &[String], include_opt_in: bool) -> crate::Result<Vec<Rule>> {
    if !ids.is_empty() {
        return ids
            .iter()
            .map(|id| {
                find(id).ok_or_else(|| crate::Error::new(format!("unknown rule: {id} (try `trimline clean --list`)")))
            })
            .collect();
    }
    let cats: Vec<RuleCategory> = categories
        .iter()
        .map(|c| RuleCategory::parse(c).ok_or_else(|| crate::Error::new(format!("unknown category: {c}"))))
        .collect::<crate::Result<_>>()?;
    Ok(all()
        .into_iter()
        .filter(|r| cats.is_empty() || cats.contains(&r.category))
        .filter(|r| include_opt_in || r.default_on)
        .collect())
}

/// What a rule found on this machine.
#[derive(Clone, Debug)]
pub struct RuleScan {
    pub rule_id: &'static str,
    pub places: Vec<(PathBuf, Scan)>,
}

impl RuleScan {
    pub fn bytes(&self) -> u64 {
        self.places.iter().map(|(_, s)| s.bytes).sum()
    }
    pub fn files(&self) -> usize {
        self.places.iter().map(|(_, s)| s.files.len()).sum()
    }
}

pub fn scan_rule(rule: &Rule, env: &Env, opts: &Options) -> RuleScan {
    let mut opts = opts.clone();
    opts.name_filter = rule.file_filter.map(str::to_string);
    let mut seen = std::collections::HashSet::new();
    let mut places = Vec::new();
    for template in rule.paths {
        for root in expand_template(template, env) {
            if seen.insert(root.clone()) {
                let scan = cleanup::scan_with(&root, &opts);
                places.push((root, scan));
            }
        }
    }
    RuleScan { rule_id: rule.id, places }
}

pub fn clean_rule(scan: &RuleScan, audit: &mut Audit) -> CleanResult {
    let mut total = CleanResult::default();
    for (root, s) in &scan.places {
        let r = cleanup::clean_logged(root, s, audit);
        total.deleted += r.deleted;
        total.freed += r.freed;
        total.skipped += r.skipped;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    #[test]
    fn ids_unique_and_paths_present() {
        let rules = all();
        let ids: std::collections::HashSet<_> = rules.iter().map(|r| r.id).collect();
        assert_eq!(ids.len(), rules.len());
        assert!(rules.iter().all(|r| !r.paths.is_empty()));
    }

    #[test]
    fn rules_never_target_user_data() {
        let banned = [
            "cookies",
            "history",
            "login data",
            "password",
            "local storage",
            "indexeddb",
            "session storage",
            "bookmarks",
            "web data",
            "favicons",
            "extensions",
            "documents",
            "desktop",
            "pictures",
        ];
        for r in all() {
            for p in r.paths {
                let low = p.to_lowercase();
                assert!(!banned.iter().any(|b| low.contains(b)), "{} targets {p}", r.id);
            }
        }
    }

    #[test]
    fn browser_and_cache_rules_end_in_cache_like_folders() {
        for r in all().iter().filter(|r| r.category == RuleCategory::Browsers) {
            for p in r.paths {
                let last = p.rsplit('\\').next().unwrap().to_lowercase();
                assert!(["cache", "code cache", "gpucache", "cache2"].contains(&last.as_str()), "{} -> {p}", r.id);
            }
        }
    }

    #[test]
    fn scan_then_clean_a_wildcard_rule() {
        let base = std::env::temp_dir().join(format!("trimline-rules-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let cache = base.join("Google/Chrome/User Data/Default/Cache");
        let profile_cache = base.join("Google/Chrome/User Data/Profile 1/Cache");
        let cookies = base.join("Google/Chrome/User Data/Default/Network");
        for d in [&cache, &profile_cache, &cookies] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(cache.join("f1"), vec![0u8; 10]).unwrap();
        fs::write(profile_cache.join("f2"), vec![0u8; 20]).unwrap();
        fs::write(cookies.join("Cookies"), b"keep me").unwrap();

        let env = Env::from_pairs(&[("LOCALAPPDATA", base.to_str().unwrap())]);
        let rule = find("browser.chrome").unwrap();
        let opts = Options { min_age: Duration::ZERO, ..Options::default() };
        let scan = scan_rule(&rule, &env, &opts);
        assert_eq!(scan.files(), 2);
        assert_eq!(scan.bytes(), 30);

        let mut audit = Audit::memory();
        let r = clean_rule(&scan, &mut audit);
        assert_eq!((r.deleted, r.freed), (2, 30));
        assert!(cookies.join("Cookies").exists(), "cookies must survive");
        assert_eq!(audit.lines().len(), 2);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn thumbnail_rule_only_touches_thumbcache_files() {
        let base = std::env::temp_dir().join(format!("trimline-thumb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dir = base.join("Microsoft/Windows/Explorer");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("thumbcache_256.db"), b"x").unwrap();
        fs::write(dir.join("iconcache_32.db"), b"x").unwrap();
        let env = Env::from_pairs(&[("LOCALAPPDATA", base.to_str().unwrap())]);
        let opts = Options { min_age: Duration::ZERO, ..Options::default() };
        let scan = scan_rule(&find("win.thumbnails").unwrap(), &env, &opts);
        assert_eq!(scan.files(), 1);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn select_defaults_exclude_opt_in_rules() {
        let def = select(&[], &[], false).unwrap();
        assert!(def.iter().all(|r| r.default_on));
        assert!(def.iter().any(|r| r.id == "browser.chrome"));
        assert!(!def.iter().any(|r| r.id == "gpu.nvidia" || r.id == "dev.npm"));
        let everything = select(&[], &[], true).unwrap();
        assert_eq!(everything.len(), all().len());
    }

    #[test]
    fn select_by_category_and_id_and_errors() {
        let gpu = select(&[], &["gpu".to_string()], true).unwrap();
        assert!(!gpu.is_empty() && gpu.iter().all(|r| r.category == RuleCategory::Gpu));
        assert!(select(&[], &["gpu".to_string()], false).unwrap().is_empty(), "opt-in needs --all");
        assert_eq!(select(&["dev.npm".to_string()], &[], false).unwrap().len(), 1, "explicit id overrides opt-in");
        assert!(select(&["nope".to_string()], &[], false).is_err());
        assert!(select(&[], &["nope".to_string()], false).is_err());
    }

    #[test]
    fn missing_env_means_nothing_found() {
        let scan = scan_rule(&find("app.discord").unwrap(), &Env::default(), &Options::default());
        assert!(scan.places.is_empty());
    }
}
