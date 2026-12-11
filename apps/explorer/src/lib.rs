//! The Explorer end of file badges: one shell icon overlay handler per status, each asking the
//! running app over its pipe whether a path has that status. `regsvr32` registers the handlers,
//! and the overlay icons are the `badges\<status>.ico` files beside this library.

#![cfg(windows)]
#![allow(non_snake_case)]

mod ask;

use std::{
    ffi::c_void,
    path::PathBuf,
    sync::atomic::{AtomicIsize, AtomicUsize, Ordering},
};
use windows::{
    core::{implement, IUnknown, Interface, Ref, BOOL, GUID, HRESULT, PCWSTR, PWSTR},
    Win32::{
        Foundation::{
            CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_POINTER, HINSTANCE,
            HMODULE, MAX_PATH, S_FALSE, S_OK,
        },
        System::{
            Com::{IClassFactory, IClassFactory_Impl},
            LibraryLoader::GetModuleFileNameW,
            SystemServices::DLL_PROCESS_ATTACH,
        },
        UI::Shell::{
            IShellIconOverlayIdentifier, IShellIconOverlayIdentifier_Impl, ISIOI_ICONFILE,
        },
    },
};

/// Each handler's class and the status it shows, in the order of `archival_sync_badges::STATUSES`.
const CLASSES: [GUID; 5] = [
    GUID::from_u128(0x581b612e_1693_47d4_b0dc_1dd2c914a6eb),
    GUID::from_u128(0xce8654f5_42ed_49d9_ab4b_18c4e7849ff2),
    GUID::from_u128(0x42c30a31_f56b_4edb_9951_5cbc407599a6),
    GUID::from_u128(0x6b5abb0f_f91b_45e5_93ae_aa7c922d6069),
    GUID::from_u128(0x3841ecca_f750_4532_9e7c_e8135dfd3031),
];

const OVERLAYS: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellIconOverlayIdentifiers";
/// Explorer loads the first fifteen handlers by name, so the name sorts early.
const NAME: &str = " ArchivalSync";

static MODULE: AtomicIsize = AtomicIsize::new(0);
static LIVE: AtomicUsize = AtomicUsize::new(0);

fn library() -> Option<PathBuf> {
    let mut path = [0u16; MAX_PATH as usize];
    let module = HMODULE(MODULE.load(Ordering::Relaxed) as *mut c_void);
    // SAFETY: `path` is a valid buffer for the call to fill.
    let length = unsafe { GetModuleFileNameW(Some(module), &mut path) } as usize;
    (length > 0 && length < path.len()).then(|| String::from_utf16_lossy(&path[..length]).into())
}

#[implement(IShellIconOverlayIdentifier)]
struct Overlay {
    status: &'static str,
}

impl Overlay {
    fn new(status: &'static str) -> Self {
        LIVE.fetch_add(1, Ordering::SeqCst);
        Overlay { status }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IShellIconOverlayIdentifier_Impl for Overlay_Impl {
    fn IsMemberOf(&self, path: &PCWSTR, _attributes: u32) -> windows::core::Result<()> {
        // SAFETY: the shell passes a NUL-terminated path.
        let path = unsafe { path.to_string() }.map_err(|_| E_FAIL)?;
        if ask::status(&path).as_deref() == Some(self.status) {
            Ok(())
        } else {
            Err(S_FALSE.into())
        }
    }

    fn GetOverlayInfo(
        &self,
        icon: PWSTR,
        capacity: i32,
        index: *mut i32,
        flags: *mut u32,
    ) -> windows::core::Result<()> {
        if icon.is_null() || index.is_null() || flags.is_null() {
            return Err(E_POINTER.into());
        }
        let file = library()
            .and_then(|library| Some(library.parent()?.join("badges")))
            .ok_or(E_FAIL)?
            .join(format!("{}.ico", self.status));
        let wide: Vec<u16> = file.to_string_lossy().encode_utf16().chain([0]).collect();
        if wide.len() > capacity as usize {
            return Err(E_FAIL.into());
        }
        // SAFETY: the shell passes a buffer of `capacity` characters and two valid pointers.
        unsafe {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), icon.0, wide.len());
            *index = 0;
            *flags = ISIOI_ICONFILE;
        }
        Ok(())
    }

    fn GetPriority(&self) -> windows::core::Result<i32> {
        Ok(0)
    }
}

#[implement(IClassFactory)]
struct Factory {
    status: &'static str,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        interface: *const GUID,
        object: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let overlay: IUnknown = Overlay::new(self.status).into();
        // SAFETY: COM passes a valid interface id and somewhere to put the object.
        unsafe { overlay.query(interface, object).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> windows::core::Result<()> {
        if lock.as_bool() {
            LIVE.fetch_add(1, Ordering::SeqCst);
        } else {
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

#[no_mangle]
extern "system" fn DllMain(module: HINSTANCE, reason: u32, _: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        MODULE.store(module.0 as isize, Ordering::Relaxed);
    }
    true.into()
}

/// # Safety
/// Called by COM with valid pointers.
#[no_mangle]
unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    interface: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    let Some(at) = CLASSES.iter().position(|known| *known == *class) else {
        return CLASS_E_CLASSNOTAVAILABLE;
    };
    let factory: IUnknown = Factory {
        status: archival_sync_badges::STATUSES[at],
    }
    .into();
    factory.query(interface, object)
}

#[no_mangle]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    if LIVE.load(Ordering::SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

fn class_key(class: &GUID) -> String {
    format!(r"SOFTWARE\Classes\CLSID\{{{class:?}}}")
}

fn register() -> windows::core::Result<()> {
    let library = library().ok_or(E_FAIL)?;
    for (class, status) in CLASSES.iter().zip(archival_sync_badges::STATUSES) {
        let server = windows_registry::LOCAL_MACHINE
            .create(format!(r"{}\InprocServer32", class_key(class)))?;
        server.set_string("", library.to_string_lossy())?;
        server.set_string("ThreadingModel", "Apartment")?;
        windows_registry::LOCAL_MACHINE
            .create(format!(r"{OVERLAYS}\{NAME} {status}"))?
            .set_string("", format!("{{{class:?}}}"))?;
    }
    Ok(())
}

#[no_mangle]
extern "system" fn DllRegisterServer() -> HRESULT {
    register().into()
}

#[no_mangle]
extern "system" fn DllUnregisterServer() -> HRESULT {
    for (class, status) in CLASSES.iter().zip(archival_sync_badges::STATUSES) {
        let _ = windows_registry::LOCAL_MACHINE.remove_tree(class_key(class));
        let _ = windows_registry::LOCAL_MACHINE.remove_tree(format!(r"{OVERLAYS}\{NAME} {status}"));
    }
    S_OK
}
