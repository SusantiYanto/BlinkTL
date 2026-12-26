//! Windows System Tray icon (Graphite optical viewfinder + Signal Cobalt shutter dot).
//! Right-click is handled by our bespoke native Win32 optical flyout (`win32_tray_menu.rs`).

use anyhow::{anyhow, Result};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub struct TrayController {
    _tray_icon: TrayIcon,
}

impl TrayController {
    pub fn new() -> Result<Self> {
        let icon = generate_optical_tray_icon()?;

        let tray_icon = TrayIconBuilder::new()
            .with_tooltip("BlinkTL — Optical Screen Translator")
            .with_icon(icon)
            .build()
            .map_err(|e| anyhow!("Failed to create System Tray icon: {e}"))?;

        Ok(Self {
            _tray_icon: tray_icon,
        })
    }
}

fn generate_optical_tray_icon() -> Result<Icon> {
    let rgba = crate::ui::optical_icon_rgba();
    Icon::from_rgba(rgba, 32, 32).map_err(|e| anyhow!("Failed to build tray icon: {e}"))
}
