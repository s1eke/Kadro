//! Windows: where the pointer is.
//!
//! NSH draws the window's buttons into a title bar that is the app's own. When the pointer
//! gets on them, the app hears that it left the window.

use windows::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::ScreenToClient,
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            GA_ROOT, GetAncestor, GetClientRect, GetCursorPos, GetWindowThreadProcessId, WindowFromPoint,
        },
    },
};

/// Whether it is in the upper right corner of the window, in an area of this size in points.
pub fn is_in_corner(width: f64, height: f64) -> bool {
    let mut at = POINT::default();
    // SAFETY: a plain call.
    unsafe { GetCursorPos(&mut at) }.is_ok() && in_corner(at, width, height)
}

/// Whether this place on the screen is there, and no other program's window lies over it.
fn in_corner(mut at: POINT, width: f64, height: f64) -> bool {
    let (mut inside, mut process) = (RECT::default(), 0);
    // SAFETY: plain calls. None of them minds that there is no window, or no longer.
    let scale = unsafe {
        let window = GetAncestor(WindowFromPoint(at), GA_ROOT);
        GetWindowThreadProcessId(window, Some(&mut process));
        let ours = process == std::process::id();
        if !ours || GetClientRect(window, &mut inside).is_err() || !ScreenToClient(window, &mut at).as_bool()
        {
            return false;
        }
        f64::from(GetDpiForWindow(window)) / 96.0
    };
    let (from_right, from_top) = (f64::from(inside.right - at.x), f64::from(at.y));
    from_right > 0.0 && from_right <= width * scale && from_top >= 0.0 && from_top < height * scale
}

#[cfg(test)]
mod tests {
    use windows::{
        Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
        },
        core::w,
    };

    use super::*;

    #[test]
    fn knows_the_corner_of_a_window() {
        let style = (WS_EX_TOPMOST | WS_EX_NOACTIVATE, w!("EDIT"), WS_POPUP | WS_VISIBLE);
        // SAFETY: plain calls; the window goes on the thread that made it.
        let (window, scale) = unsafe {
            let window =
                CreateWindowExW(style.0, style.1, None, style.2, 40, 50, 400, 300, None, None, None, None);
            let window = window.unwrap();
            (window, f64::from(GetDpiForWindow(window)) / 96.0)
        };
        let corner = |x, y| in_corner(POINT { x, y }, 100.0 / scale, 40.0 / scale);
        assert!(corner(439, 50) && corner(341, 89) && corner(400, 70));
        assert!(!corner(339, 70) && !corner(400, 90) && !corner(60, 60));
        // Beside the window, whatever is there.
        assert!(!corner(440, 70) && !corner(400, 49));
        // SAFETY: see above.
        unsafe { DestroyWindow(window).unwrap() };
        assert!(!corner(400, 70));
    }
}
