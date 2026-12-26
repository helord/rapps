//! What differs between Windows and macOS. Both modules offer the same names.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// Whether a program has the name of this one.
fn named_like_us(p: &std::path::Path) -> bool {
    std::env::current_exe().is_ok_and(|us| us.file_name() == p.file_name())
}

#[cfg(not(any(windows, target_os = "macos")))]
compile_error!("rapps runs on Windows and macOS");
