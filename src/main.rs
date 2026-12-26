#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod capture;
mod config;
mod ocr;
mod offline_manager;
mod translator;
mod ui;

use crate::config::AppConfig;
use crate::translator::cache::TranslationCache;
use crate::translator::offline_ct2::OfflineCt2Engine;
use crate::ui::dashboard::DashboardApp;
use crate::ui::SharedAppState;
use eframe::egui;
use std::sync::{Arc, Mutex};

#[cfg(target_os = "windows")]
mod win_init {
    use crate::ui::win32_service::signal_existing_instance_to_show;
    use windows::core::w;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;

    /// RAII guard for the Windows Named Mutex ensuring only one BlinkTL instance runs (Win10 & Win11).
    pub struct SingleInstanceGuard(HANDLE);

    impl SingleInstanceGuard {
        pub fn acquire() -> Option<Self> {
            unsafe {
                let handle =
                    CreateMutexW(None, false, w!("Local\\BlinkTL_SingleInstance_v1")).ok()?;
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    return None;
                }
                Some(Self(handle))
            }
        }
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// Enable PerMonitorV2 DPI awareness (Windows 10 1703+ & Windows 11), with safe fallback
    /// to `SetProcessDPIAware` on older Windows 10 builds.
    pub fn init_dpi() {
        unsafe {
            if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
                let _ = SetProcessDPIAware();
            }
        }
    }

    pub fn wake_existing() {
        signal_existing_instance_to_show();
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();

    #[cfg(target_os = "windows")]
    win_init::init_dpi();

    // Single-Instance Guard (Windows Named Mutex / Linux Unix Domain Socket + Wayland CLI IPC)
    #[cfg(target_os = "windows")]
    let _single_instance = match win_init::SingleInstanceGuard::acquire() {
        Some(guard) => guard,
        None => {
            win_init::wake_existing();
            return Ok(());
        }
    };

    #[cfg(not(target_os = "windows"))]
    {
        let ipc_cmd = if args.iter().any(|a| a == "--snip") {
            "SNIP"
        } else if args.iter().any(|a| a == "--image-ocr") {
            "IMAGE_OCR"
        } else if args.iter().any(|a| a == "--overlay") {
            "OVERLAY"
        } else if args.iter().any(|a| a == "--show-box") {
            "SHOW_BOX"
        } else {
            "SHOW"
        };
        if crate::ui::linux_service::try_signal_existing_instance(ipc_cmd) {
            return Ok(());
        }
    }

    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("blinktl=info")),
        )
        .try_init();

    let config = AppConfig::load();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime");

    let shared = Arc::new(Mutex::new(SharedAppState::new(config)));
    let offline_engine = Arc::new(OfflineCt2Engine::new());
    let cache = Arc::new(TranslationCache::new());
    {
        let shared_ref = Arc::clone(&shared);
        let _guard = rt.enter();
        offline_engine.start_auto_unload_reaper(move || {
            shared_ref
                .lock()
                .map(|s| s.config.offline.auto_unload_minutes)
                .unwrap_or(5)
        });
    }

    let rt_handle = rt.handle().clone();
    let start_minimized = args.iter().any(|a| a == "--minimized");

    let window_icon = egui::IconData {
        rgba: crate::ui::optical_icon_rgba(),
        width: 32,
        height: 32,
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("BlinkTL")
            .with_icon(Arc::new(window_icon))
            .with_visible(!start_minimized)
            .with_inner_size(egui::vec2(820.0, 510.0))
            .with_min_inner_size(egui::vec2(500.0, 400.0)),
        ..Default::default()
    };

    eframe::run_native(
        "BlinkTL",
        options,
        Box::new(move |cc| {
            #[cfg(target_os = "windows")]
            let service = crate::ui::win32_service::spawn_win32_service(
                Arc::clone(&shared),
                rt_handle,
                Arc::clone(&offline_engine),
                Arc::clone(&cache),
                cc.egui_ctx.clone(),
            );
            #[cfg(not(target_os = "windows"))]
            let service = crate::ui::linux_service::spawn_platform_service(
                Arc::clone(&shared),
                rt_handle,
                Arc::clone(&offline_engine),
                Arc::clone(&cache),
                cc.egui_ctx.clone(),
            );
            Ok(Box::new(DashboardApp::new(
                cc,
                shared,
                rt,
                offline_engine,
                cache,
                service,
            )))
        }),
    )
}
