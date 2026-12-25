//! What moa takes over from the settings of Windows.

use std::{ffi::c_void, time::Duration};
use windows::{
    Win32::{
        Globalization::GetUserDefaultUILanguage,
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{
                GetCaretBlinkTime, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
                SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
                SystemParametersInfoW,
            },
        },
    },
    core::{BOOL, PCSTR, w},
};

const LANG_KOREAN: u16 = 0x12;

#[derive(Clone, Copy, Debug)]
pub struct System {
    pub korean: bool,
    pub reduce_motion: bool,
    pub high_contrast: bool,
    /// `None` when Windows does not blink the caret.
    pub blink: Option<Duration>,
}

impl System {
    pub fn read() -> Self {
        let mut animations = BOOL(1);
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        parameter(SPI_GETCLIENTAREAANIMATION, 0, &mut animations);
        parameter(SPI_GETHIGHCONTRAST, contrast.cbSize, &mut contrast);
        let blink = unsafe { GetCaretBlinkTime() };
        Self {
            korean: korean(),
            reduce_motion: !animations.as_bool(),
            high_contrast: contrast.dwFlags.contains(HCF_HIGHCONTRASTON),
            blink: (blink != u32::MAX && blink > 0).then(|| Duration::from_millis(blink.into())),
        }
    }
}

pub fn korean() -> bool {
    // The low ten bits are the language, the rest is the region.
    let language = unsafe { GetUserDefaultUILanguage() };
    language & 0x3ff == LANG_KOREAN
}

/// Leaves `value` alone if Windows does not know the setting.
fn parameter<T>(which: SYSTEM_PARAMETERS_INFO_ACTION, size: u32, value: &mut T) {
    let _ = unsafe {
        SystemParametersInfoW(
            which,
            size,
            Some(std::ptr::from_mut(value).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
}

/// Lets native menus be dark when Windows is. There is no documented way, so without this function
/// they stay light.
pub fn follow_dark_menus() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const ALLOW_DARK: i32 = 1;
    unsafe {
        if let Ok(module) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            && let Some(set) = GetProcAddress(module, PCSTR(SET_PREFERRED_APP_MODE as *const u8))
        {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            set(ALLOW_DARK);
        }
    }
}
