//! Helpers for tests.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// A fresh folder under the system temp directory, removed on drop.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(tag: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "rageflow-test-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A fake runtime folder: not a working vodka.exe, only bytes with markers,
/// used to test layout checks and the manifest.
pub fn fake_runtime(root: &Path, build: &str) -> PathBuf {
    use std::fs;
    fs::create_dir_all(root.join("D3D12")).unwrap();
    fs::create_dir_all(root.join("shader-replace")).unwrap();
    fs::create_dir_all(root.join("data/7952987A")).unwrap();
    let exe = format!("MZ test bytes VODKA-BUILD-ID:{build}; VODKA-CPU:x86-64-v3; end");
    fs::write(root.join(crate::runtime::EXE), exe).unwrap();
    fs::write(root.join("D3D12/D3D12Core.dll"), b"agility").unwrap();
    fs::write(root.join("shader-replace/0123456789abcdef.compute.dxil"), b"dxil").unwrap();
    fs::write(root.join("data/7952987A/settings.ini"), b"personal").unwrap();
    fs::write(root.join("vodka-launcher.exe"), b"launcher").unwrap();
    root.to_path_buf()
}
