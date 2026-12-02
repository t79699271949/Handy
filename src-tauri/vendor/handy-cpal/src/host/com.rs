//! Handles COM initialization and cleanup.

use std::{io::Error as IoError, marker::PhantomData};

use windows::Win32::{
    Foundation::RPC_E_CHANGED_MODE,
    System::Com::{
        CoGetApartmentType, CoInitializeEx, CoTaskMemFree, CoUninitialize, APTTYPE,
        APTTYPEQUALIFIER, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
    },
};

thread_local!(static COM_INITIALIZED: ComInitialized = {
    unsafe {
        // WASAPI capture on virtual drivers (VMware Horizon / Teradici, RDP) rejects
        // IAudioClient::Initialize with E_INVALIDARG when the caller sits in a single-threaded
        // apartment: the recorders that do work in those sessions (Media Foundation, DirectShow)
        // run multithreaded. Upstream picks STA for ASIO and winit, neither of which this build
        // uses, so streams are built in MTA. HANDY_CPAL_COM_STA=1 restores the upstream choice,
        // in case a driver objects the other way round.
        let mta = std::env::var_os("HANDY_CPAL_COM_STA").is_none();
        let flags = if mta {
            COINIT_MULTITHREADED
        } else {
            COINIT_APARTMENTTHREADED
        };
        let result = CoInitializeEx(None, flags);
        if result.is_ok() || result == RPC_E_CHANGED_MODE {
            // Say which apartment the thread really ended up in: RPC_E_CHANGED_MODE means
            // something already initialised it the other way, and the request above was ignored.
            let mut apartment = APTTYPE(0);
            let mut qualifier = APTTYPEQUALIFIER(0);
            let query = CoGetApartmentType(&mut apartment, &mut qualifier);
            log::info!(
                "cpal: COM {:?} on thread {:?} -> hresult {:#010x} (apartment {:#x}, qualifier {:#x}, query ok {})",
                if mta { "MTA" } else { "STA" },
                std::thread::current().id(),
                result.0,
                apartment.0,
                qualifier.0,
                query.is_ok()
            );
            ComInitialized {
                result,
                _ptr: PhantomData,
            }
        } else {
            // COM initialization failed in another way, something is really wrong.
            panic!(
                "Failed to initialize COM: {}",
                IoError::from_raw_os_error(result.0)
            );
        }
    }
});

/// RAII object that guards the fact that COM is initialized.
///
// We store a raw pointer because it's the only way at the moment to remove `Send`/`Sync` from the
// object.
struct ComInitialized {
    result: windows::core::HRESULT,
    _ptr: PhantomData<*mut ()>,
}

impl Drop for ComInitialized {
    fn drop(&mut self) {
        // Need to avoid calling CoUninitialize() if CoInitializeEx failed since it may have
        // returned RPC_E_MODE_CHANGED - which is OK, see above.
        if self.result.is_ok() {
            unsafe { CoUninitialize() };
        }
    }
}

/// RAII wrapper for COM-allocated wide strings freed with `CoTaskMemFree`.
pub(super) struct ComString(pub windows::core::PWSTR);

impl Drop for ComString {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.as_ptr() as *mut _)) }
    }
}

/// Ensures that COM is initialized in this thread.
pub fn com_initialized() {
    COM_INITIALIZED.with(|_| {});
}
