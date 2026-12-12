// Modified by Longbridge for gpui-fast.
#![cfg(target_os = "windows")]

mod clipboard;
mod destination_list;
mod dialog;
mod direct_manipulation;
mod direct_write;
mod dispatcher;
mod display;
mod events;
mod fast;
mod graphics;
mod keyboard;
mod platform;
mod system_notifications;
mod system_settings;
mod util;
mod vsync;
mod window;
mod wrapper;

pub(crate) use clipboard::*;
pub(crate) use destination_list::*;
pub(crate) use direct_write::*;
pub(crate) use dispatcher::*;
pub(crate) use display::*;
pub(crate) use events::*;
pub(crate) use keyboard::*;
pub(crate) use platform::*;
pub(crate) use system_notifications::*;
pub(crate) use system_settings::*;
pub(crate) use util::*;
pub(crate) use vsync::*;
pub(crate) use window::*;
pub(crate) use wrapper::*;

pub use platform::WindowsPlatform;

// ideae patch (ime-scale): the app's interface scale (ideae's src/ui_scale.rs), which wraps this platform: its windows
// tell gpui they are smaller by it. What gpui gives the input method in its own places is turned into the window's
// here, where the wrapper does not reach.
pub static INTERFACE_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

pub(crate) fn interface_scale() -> f32 {
    f32::from_bits(INTERFACE_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

pub(crate) use windows::Win32::Foundation::HWND;
