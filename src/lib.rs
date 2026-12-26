//! Trimline: a reversible, previewed Windows optimizer.
//!
//! Design rules:
//! * Every change is planned first and shown before it runs.
//! * Every registry change records the previous value in a journal, so it can be undone.
//! * Nothing here weakens Windows security (Defender, UAC, SmartScreen are deliberately absent).
//! * The engine is OS-neutral. Windows backends sit behind `cfg(windows)`; elsewhere a
//!   dry-run backend lets the whole flow be exercised and tested.

pub mod analyzer;
pub mod appdata;
pub mod audit;
pub mod catalog;
pub mod cleanup;
pub mod cpu;
pub mod debloat;
pub mod devclean;
pub mod dupes;
pub mod engine;
pub mod error;
pub mod fsutil;
pub mod glob;
pub mod installer;
pub mod journal;
pub mod memory;
pub mod power;
pub mod registry;
pub mod rules;
pub mod schedule;
pub mod sysmon;
pub mod systools;
pub mod tweak;

#[cfg(feature = "gui")]
pub mod gui;

pub use error::{Error, Result};
