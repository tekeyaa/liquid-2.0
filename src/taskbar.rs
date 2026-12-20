//! Windows taskbar Jump List. No shell command strings or elevated operations.
#[cfg(target_os="windows")]
mod imp {
    use windows::{core::{w,HSTRING,Interface,Result},
        Win32::{System::Com::{CoCreateInstance,CoInitializeEx,CoUninitialize,CLSCTX_INPROC_SERVER,COINIT_APARTMENTTHREADED,StructuredStorage::PROPVARIANT},
        Storage::EnhancedStorage::PKEY_Title,
        UI::Shell::{DestinationList,EnumerableObjectCollection,ICustomDestinationList,IShellLinkW,ShellLink,
            SetCurrentProcessExplicitAppUserModelID,Common::{IObjectArray,IObjectCollection},PropertiesSystem::IPropertyStore}}};

    pub fn identify() {
        // Set the application identity before any windows are created.
        unsafe { let _ = SetCurrentProcessExplicitAppUserModelID(w!("tekeyaa.liquid.desktop")); }
    }

    pub fn register() {
        std::thread::spawn(|| { if let Err(e) = create() { eprintln!("Windows Jump List unavailable: {e}"); } });
    }

    fn create() -> Result<()> {
        let exe = std::env::current_exe().map_err(|_| windows::core::Error::from_hresult(windows::core::HRESULT(0x80004005u32 as i32)))?;
        // COM is initialized and used exclusively on this worker thread.
        unsafe {
            CoInitializeEx(None,COINIT_APARTMENTTHREADED).ok()?;
            struct Apartment;
            impl Drop for Apartment { fn drop(&mut self) { unsafe { CoUninitialize(); } } }
            let _apartment = Apartment;
            let list: ICustomDestinationList = CoCreateInstance(&DestinationList,None,CLSCTX_INPROC_SERVER)?;
            list.SetAppID(w!("tekeyaa.liquid.desktop"))?;
            let mut min_slots = 0;
            let _removed: IObjectArray = list.BeginList(&mut min_slots)?;
            let build = (|| -> Result<()> {
                let link: IShellLinkW = CoCreateInstance(&ShellLink,None,CLSCTX_INPROC_SERVER)?;
                link.SetPath(&HSTRING::from(exe.as_os_str()))?;
                link.SetArguments(w!("--new-window"))?;
                link.SetDescription(w!("Open a new liquid window"))?;
                let props: IPropertyStore = link.cast()?;
                let title: PROPVARIANT = "New window".into();
                props.SetValue(&PKEY_Title,&title)?;
                props.Commit()?;
                let collection: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection,None,CLSCTX_INPROC_SERVER)?;
                collection.AddObject(&link)?;
                let array: IObjectArray = collection.cast()?;
                list.AddUserTasks(&array)?;
                list.CommitList()
            })();
            if build.is_err() { let _ = list.AbortList(); }
            build
        }
    }
}
#[cfg(target_os="windows")]
pub use imp::{identify,register};
#[cfg(not(target_os="windows"))]
pub fn identify() {}
#[cfg(not(target_os="windows"))]
pub fn register() {}
