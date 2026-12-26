//! Tiny glob + environment-variable path expansion. Written for rule templates such as
//! `%LOCALAPPDATA%\Google\Chrome\User Data\*\Cache`. Wildcards match whole path components.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

/// Case-insensitive match supporting `*` (any run) and `?` (any one character).
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Environment snapshot. Keys are stored upper-case so `%LocalAppData%` and
/// `%LOCALAPPDATA%` both work. Injectable so rule expansion is testable anywhere.
#[derive(Clone, Debug, Default)]
pub struct Env(HashMap<String, String>);

impl Env {
    pub fn from_process() -> Self {
        Env(std::env::vars_os()
            .map(|(k, v)| (k.to_string_lossy().to_uppercase(), v.to_string_lossy().into_owned()))
            .collect())
    }

    pub fn from_pairs(pairs: &[(&str, &str)]) -> Self {
        Env(pairs.iter().map(|(k, v)| (k.to_uppercase(), v.to_string())).collect())
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(&key.to_uppercase()).map(String::as_str)
    }
}

/// Replace `%NAME%` tokens. Returns `None` if a variable is unset or a `%` is unmatched,
/// so a rule for a feature this machine doesn't have simply expands to nothing.
pub fn expand_vars(template: &str, env: &Env) -> Option<String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let j = after.find('%')?;
        out.push_str(env.get(&after[..j])?);
        rest = &after[j + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// Expand a template into the paths that actually exist. Relative templates are rejected.
pub fn expand_template(template: &str, env: &Env) -> Vec<PathBuf> {
    let Some(s) = expand_vars(template, env) else { return Vec::new() };
    let (start, rest): (PathBuf, &str) = if let Some(rest) = s.strip_prefix('/') {
        (PathBuf::from("/"), rest)
    } else if s.len() >= 2 && s.as_bytes()[1] == b':' {
        (PathBuf::from(format!("{}\\", &s[..2])), s[2..].trim_start_matches(['/', '\\']))
    } else {
        return Vec::new();
    };

    let comps: Vec<&str> = rest.split(['/', '\\']).filter(|c| !c.is_empty()).collect();
    let mut current = vec![start];
    for (i, comp) in comps.iter().enumerate() {
        let last = i + 1 == comps.len();
        let mut next = Vec::new();
        for base in &current {
            if comp.contains('*') || comp.contains('?') {
                let Ok(rd) = fs::read_dir(base) else { continue };
                for entry in rd.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if wildcard_match(comp, &name) && (last || entry.path().is_dir()) {
                        next.push(entry.path());
                    }
                }
            } else {
                next.push(base.join(comp));
            }
        }
        current = next;
    }
    current.retain(|p| p.exists());
    current.sort();
    current.dedup();
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_basics() {
        assert!(wildcard_match("thumbcache_*.db", "ThumbCache_256.db"));
        assert!(wildcard_match("*", "anything"));
        assert!(wildcard_match("a?c", "abc"));
        assert!(wildcard_match("cache", "Cache"));
        assert!(!wildcard_match("cache", "cache2"));
        assert!(!wildcard_match("thumbcache_*.db", "iconcache_32.db"));
        assert!(wildcard_match("*cache*", "GPUCache"));
    }

    #[test]
    fn vars_expand_or_fail_cleanly() {
        let env = Env::from_pairs(&[("LocalAppData", "/x")]);
        assert_eq!(expand_vars("%LOCALAPPDATA%/a", &env).as_deref(), Some("/x/a"));
        assert_eq!(expand_vars("%NOPE%/a", &env), None);
        assert_eq!(expand_vars("50%/a", &env), None);
    }

    #[test]
    fn templates_expand_wildcards_to_existing_dirs_only() {
        let base = std::env::temp_dir().join(format!("trimline-glob-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        for d in ["User Data/Default/Cache", "User Data/Profile 1/Cache", "User Data/Crashpad"] {
            fs::create_dir_all(base.join(d)).unwrap();
        }
        let env = Env::from_pairs(&[("LOCALAPPDATA", base.to_str().unwrap())]);
        let found = expand_template("%LOCALAPPDATA%\\User Data\\*\\Cache", &env);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(expand_template("%LOCALAPPDATA%\\Nope\\*\\Cache", &env).is_empty());
        assert!(expand_template("relative\\path", &env).is_empty());
        let _ = fs::remove_dir_all(base);
    }
}
