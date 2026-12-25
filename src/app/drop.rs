//! Files dragged onto the window: themes are imported, anything else pastes its path.

use super::{App, clipboard};
use crate::{theme, ui::DropHint};
use std::{
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    Win32::{
        Foundation::{HWND, POINTL},
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
            Ole::{
                CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget,
                IDropTarget_Impl, ReleaseStgMedium,
            },
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::Shell::HDROP,
    },
    core::{Ref, Result, implement},
};

const MAX_THEME_BYTES: u64 = 1024 * 1024;
/// More files than this are no theme import, and reading them would hold up the drag.
const MAX_THEMES: usize = 50;

#[implement(IDropTarget)]
pub struct DropTarget {
    /// The window handle. COM objects have to be free of references to one thread's data, though
    /// calls to this one only come in on the thread of the window.
    window: isize,
    accepts: AtomicBool,
}

impl DropTarget {
    pub fn new(window: HWND) -> Self {
        Self {
            window: window.0 as isize,
            accepts: AtomicBool::new(false),
        }
    }

    fn app(&self) -> Option<Rc<App>> {
        App::of(HWND(self.window as *mut c_void))
    }

    fn hint(&self, hint: Option<DropHint>) {
        if let Some(app) = self.app() {
            app.state.borrow_mut().set_drop_hint(hint);
            app.settle();
        }
    }

    fn effect(&self) -> DROPEFFECT {
        if self.accepts.load(Ordering::Relaxed) {
            DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        }
    }
}

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = files(data);
        self.accepts.store(!files.is_empty(), Ordering::Relaxed);
        self.hint(purpose(&files));
        unsafe { *effect = self.effect() };
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe { *effect = self.effect() };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.hint(None);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = files(data);
        self.hint(None);
        unsafe { *effect = self.effect() };
        if let (Some(app), Some(purpose)) = (self.app(), purpose(&files)) {
            app.drop_files(&files, purpose);
        }
        Ok(())
    }
}

fn files(data: Ref<IDataObject>) -> Vec<PathBuf> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    unsafe {
        let Some(mut medium) = data.as_ref().and_then(|data| data.GetData(&format).ok()) else {
            return Vec::new();
        };
        let files = clipboard::files_in(HDROP(medium.u.hGlobal.0));
        ReleaseStgMedium(&mut medium);
        files
    }
}

/// `None` without files.
pub fn purpose(files: &[PathBuf]) -> Option<DropHint> {
    let themes = files.len() <= MAX_THEMES && files.iter().all(|file| is_theme(file));
    (!files.is_empty()).then_some(if themes {
        DropHint::ImportTheme
    } else {
        DropHint::PastePath
    })
}

fn is_theme(file: &Path) -> bool {
    // A broken theme should be reported, not pasted.
    let named = file
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("itermcolors"));
    let small =
        || fs::metadata(file).is_ok_and(|data| data.is_file() && data.len() <= MAX_THEME_BYTES);
    named || (small() && fs::read(file).is_ok_and(|bytes| theme::parse("", &bytes).is_ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_themes_are_imported() {
        let folder = std::env::temp_dir().join(format!("moa-drop-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = |name: &str, text: &str| {
            let path = folder.join(name);
            fs::write(&path, text).unwrap();
            path
        };
        let mut theme = String::from("background = 000000\nforeground = ffffff\n");
        for index in 0..16 {
            theme += &format!("palette = {index}=#aabbcc\n");
        }
        let theme = file("odd.name", &theme);
        let broken = file("broken.itermcolors", "nothing");
        let notes = file("notes.txt", "background music");
        assert_eq!(purpose(&[]), None);
        let both = [theme.clone(), broken];
        assert_eq!(purpose(&both), Some(DropHint::ImportTheme));
        assert_eq!(purpose(&[theme, notes]), Some(DropHint::PastePath));
        assert_eq!(
            purpose(std::slice::from_ref(&folder)),
            Some(DropHint::PastePath)
        );
        fs::remove_dir_all(folder).unwrap();
    }
}
