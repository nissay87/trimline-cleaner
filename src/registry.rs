use crate::error::Result;
use crate::tweak::{Hive, RegValue};
use std::collections::HashMap;

/// Minimal registry surface the engine needs. Swappable so the engine is testable anywhere.
pub trait RegistryBackend {
    fn read(&self, hive: Hive, path: &str, name: &str) -> Result<Option<RegValue>>;
    fn write(&mut self, hive: Hive, path: &str, name: &str, value: &RegValue) -> Result<()>;
    /// Deleting an absent value is not an error.
    fn delete(&mut self, hive: Hive, path: &str, name: &str) -> Result<()>;
    /// Human-readable backend name, shown in the UI so dry-run is never mistaken for real.
    fn describe(&self) -> &'static str;
    /// True if changes made through this backend really alter the machine.
    fn is_live(&self) -> bool;
}

/// In-memory registry. Used as the dry-run backend on non-Windows hosts and in tests.
#[derive(Default, Debug, Clone)]
pub struct MemoryRegistry {
    values: HashMap<(Hive, String, String), RegValue>,
}

impl MemoryRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn key(hive: Hive, path: &str, name: &str) -> (Hive, String, String) {
        // Registry paths and value names are case-insensitive.
        (hive, path.to_ascii_lowercase(), name.to_ascii_lowercase())
    }
}

impl RegistryBackend for MemoryRegistry {
    fn read(&self, hive: Hive, path: &str, name: &str) -> Result<Option<RegValue>> {
        Ok(self.values.get(&Self::key(hive, path, name)).cloned())
    }

    fn write(&mut self, hive: Hive, path: &str, name: &str, value: &RegValue) -> Result<()> {
        self.values.insert(Self::key(hive, path, name), value.clone());
        Ok(())
    }

    fn delete(&mut self, hive: Hive, path: &str, name: &str) -> Result<()> {
        self.values.remove(&Self::key(hive, path, name));
        Ok(())
    }

    fn describe(&self) -> &'static str {
        "dry-run (in-memory, nothing on this machine is changed)"
    }

    fn is_live(&self) -> bool {
        false
    }
}

#[cfg(windows)]
pub mod windows_impl {
    use super::*;
    use crate::error::Error;
    use winreg::RegKey;
    use winreg::RegValue as RawValue;
    use winreg::enums::*;

    pub struct WindowsRegistry;

    fn root(hive: Hive) -> RegKey {
        RegKey::predef(match hive {
            Hive::Hklm => HKEY_LOCAL_MACHINE,
            Hive::Hkcu => HKEY_CURRENT_USER,
        })
    }

    fn err(what: &str, path: &str, e: std::io::Error) -> Error {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            Error::new(format!("{what} {path}: access denied (run as Administrator)"))
        } else {
            Error::new(format!("{what} {path}: {e}"))
        }
    }

    impl RegistryBackend for WindowsRegistry {
        fn read(&self, hive: Hive, path: &str, name: &str) -> Result<Option<RegValue>> {
            let key = match root(hive).open_subkey_with_flags(path, KEY_READ) {
                Ok(k) => k,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(err("open", path, e)),
            };
            let raw: RawValue = match key.get_raw_value(name) {
                Ok(v) => v,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(err("read", path, e)),
            };
            match raw.vtype {
                REG_DWORD if raw.bytes.len() == 4 => {
                    let b = [raw.bytes[0], raw.bytes[1], raw.bytes[2], raw.bytes[3]];
                    Ok(Some(RegValue::Dword(u32::from_le_bytes(b))))
                }
                REG_SZ => {
                    let units: Vec<u16> = raw
                        .bytes
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|&u| u != 0)
                        .collect();
                    Ok(Some(RegValue::Sz(String::from_utf16_lossy(&units))))
                }
                // A value of a type we don't manage: treat as foreign, never overwrite silently.
                other => Err(Error::new(format!("{}\\{path}\\{name} has unsupported registry type {other:?}", hive))),
            }
        }

        fn write(&mut self, hive: Hive, path: &str, name: &str, value: &RegValue) -> Result<()> {
            let (key, _) = root(hive).create_subkey_with_flags(path, KEY_WRITE).map_err(|e| err("create", path, e))?;
            let written = match value {
                RegValue::Dword(v) => key.set_value(name, v),
                RegValue::Sz(s) => key.set_value(name, s),
            };
            written.map_err(|e| err("write", path, e))
        }

        fn delete(&mut self, hive: Hive, path: &str, name: &str) -> Result<()> {
            let key = match root(hive).open_subkey_with_flags(path, KEY_WRITE) {
                Ok(k) => k,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(err("open", path, e)),
            };
            match key.delete_value(name) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(err("delete", path, e)),
            }
        }

        fn describe(&self) -> &'static str {
            "Windows registry (live)"
        }

        fn is_live(&self) -> bool {
            true
        }
    }
}

/// The backend for this host: the real registry on Windows, a dry-run store elsewhere.
pub fn system_registry() -> Box<dyn RegistryBackend> {
    #[cfg(windows)]
    {
        Box::new(windows_impl::WindowsRegistry)
    }
    #[cfg(not(windows))]
    {
        Box::new(MemoryRegistry::new())
    }
}
