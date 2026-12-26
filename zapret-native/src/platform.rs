//! Windows integration. Network settings change only on explicit user action.
use std::{io, path::{Path, PathBuf}, process::Command};

#[cfg(windows)]
mod native {
    use super::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{ffi::OsStr, os::windows::{ffi::OsStrExt, process::CommandExt}, ptr};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Graphics::Dwm::DwmSetWindowAttribute,
        Networking::WinInet::InternetSetOptionW,
        System::Threading::{GetExitCodeProcess, WaitForSingleObject},
        UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS},
    };
    use winreg::{enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE}, RegKey};

    const INTERNET: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    fn key() -> io::Result<RegKey> { RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(INTERNET, KEY_READ|KEY_WRITE) }
    fn refresh() { unsafe { InternetSetOptionW(ptr::null_mut(), 39, ptr::null_mut(), 0); InternetSetOptionW(ptr::null_mut(), 37, ptr::null_mut(), 0); } }
    fn optional<T: winreg::types::FromRegValue>(key:&RegKey,name:&str)->io::Result<Option<T>>{
        match key.get_value(name){Ok(v)=>Ok(Some(v)),Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(None),Err(e)=>Err(e)}
    }
    fn restore<T:winreg::types::ToRegValue>(key:&RegKey,name:&str,value:&Option<T>)->io::Result<()>{
        if let Some(v)=value {key.set_value(name,v)} else {match key.delete_value(name){Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(()),r=>r}}
    }

    pub struct ProxyGuard { old_enable: Option<u32>, old_server: Option<String>, owned: bool }
    impl ProxyGuard {
        pub fn enable()->io::Result<Self>{
            let k=key()?;
            let old_enable=optional::<u32>(&k,"ProxyEnable")?;
            let old_server=optional::<String>(&k,"ProxyServer")?;
            let pac=optional::<String>(&k,"AutoConfigURL")?;
            if old_enable.unwrap_or(0)!=0 || pac.is_some_and(|s|!s.is_empty()){
                return Err(io::Error::other("В Windows уже задан прокси или PAC. Настройки не изменены."));
            }
            k.set_value("ProxyServer",&crate::proxy::ADDRESS)?;
            if let Err(e)=k.set_value("ProxyEnable",&1u32){let _=restore(&k,"ProxyServer",&old_server);return Err(e);}
            refresh();Ok(Self{old_enable,old_server,owned:true})
        }
        pub fn disable(&mut self)->io::Result<()>{
            if !self.owned{return Ok(());}
            let k=key()?;
            if optional::<String>(&k,"ProxyServer")?.as_deref()==Some(crate::proxy::ADDRESS)
                && optional::<u32>(&k,"ProxyEnable")?==Some(1) {
                // Disable first, so even a failed server-value restoration does not leave a dead proxy.
                restore(&k,"ProxyEnable",&self.old_enable)?;
                restore(&k,"ProxyServer",&self.old_server)?;
                refresh();
            }
            self.owned=false;Ok(())
        }
    }
    impl Drop for ProxyGuard {fn drop(&mut self){let _=self.disable();}}

    pub fn backdrop(cc:&eframe::CreationContext<'_>)->bool{
        let Ok(handle)=cc.window_handle() else{return false;};
        let RawWindowHandle::Win32(h)=handle.as_raw() else{return false;};
        let hwnd=h.hwnd.get() as *mut std::ffi::c_void;
        let dark=1i32;let acrylic=3i32;
        #[repr(C)] struct Margins { left:i32,right:i32,top:i32,bottom:i32 }
        #[link(name="dwmapi")]
        unsafe extern "system" { fn DwmExtendFrameIntoClientArea(hwnd:*mut std::ffi::c_void, margins:*const Margins)->i32; }
        let margins=Margins{left:-1,right:-1,top:-1,bottom:-1};
        // A system-composited transient backdrop is real Windows acrylic; older Windows versions return failure.
        unsafe {
            DwmSetWindowAttribute(hwnd,20,(&dark as *const i32).cast(),4);
            DwmSetWindowAttribute(hwnd,38,(&acrylic as *const i32).cast(),4)>=0 && DwmExtendFrameIntoClientArea(hwnd,&margins)>=0
        }
    }
    fn wide(s:&OsStr)->Vec<u16>{s.encode_wide().chain([0]).collect()}
    fn powershell()->io::Result<PathBuf>{
        let root=std::env::var_os("SystemRoot").ok_or_else(||io::Error::other("SystemRoot unavailable"))?;
        Ok(PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
    }
    fn checked_file(root:&Path,relative:&str)->io::Result<PathBuf>{
        let root=root.canonicalize()?;
        let file=root.join(relative).canonicalize()?;
        if !file.starts_with(&root)||!file.is_file(){return Err(io::Error::other("Компонент вне папки приложения."));}
        Ok(file)
    }
    pub fn voice_available(root:&Path)->bool{
        ["Voice-Session.ps1","tun.json",r"engine\sing-box.exe"].iter().all(|p|checked_file(root,p).is_ok())
    }
    fn stop_file()->io::Result<PathBuf>{
        let dir=PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or_else(||io::Error::other("LOCALAPPDATA unavailable"))?).join("Luminary");
        std::fs::create_dir_all(&dir)?;Ok(dir.join(format!("stop-{}",std::process::id())))
    }
    pub struct Voice { handle: HANDLE, stop: PathBuf }
    // A Windows kernel process handle may be used from another thread.
    unsafe impl Send for Voice {}
    impl Voice {
        pub fn start(root:&Path)->io::Result<Self>{
            if !voice_available(root){return Err(io::Error::other("Не найдены Voice-Session.ps1, tun.json или engine/sing-box.exe."));}
            let script=checked_file(root,"Voice-Session.ps1")?;
            let stop=stop_file()?;
            if stop.exists(){std::fs::remove_file(&stop)?;}
            let exe=wide(powershell()?.as_os_str());
            let verb=wide(OsStr::new("runas"));
            let params=wide(OsStr::new(&format!("-NoProfile -File \"{}\" -ExpectedOwner {}",script.display(),std::process::id())));
            let dir=wide(root.as_os_str());
            let mut info:SHELLEXECUTEINFOW=unsafe{std::mem::zeroed()};
            info.cbSize=std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask=SEE_MASK_NOCLOSEPROCESS;info.lpVerb=verb.as_ptr();info.lpFile=exe.as_ptr();
            info.lpParameters=params.as_ptr();info.lpDirectory=dir.as_ptr();info.nShow=0;
            if unsafe{ShellExecuteExW(&mut info)}==0{return Err(io::Error::last_os_error());}
            if info.hProcess.is_null(){return Err(io::Error::other("Нет дескриптора процесса TUN."));}
            Ok(Self{handle:info.hProcess,stop})
        }
        pub fn exit_code(&self)->Option<u32>{
            if unsafe{WaitForSingleObject(self.handle,0)}!=0{return None;}
            let mut code=0;
            if unsafe{GetExitCodeProcess(self.handle,&mut code)}!=0{Some(code)}else{Some(u32::MAX)}
        }
        pub fn stop(&self)->io::Result<()>{std::fs::write(&self.stop,b"stop")}
    }
    impl Drop for Voice {fn drop(&mut self){if self.exit_code().is_none(){let _=self.stop();}unsafe{CloseHandle(self.handle);}}}

    pub fn launch_discord(root:&Path, our_proxy:bool)->io::Result<()>{
        if our_proxy {
            let local=PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or_else(||io::Error::other("LOCALAPPDATA unavailable"))?).join("Discord");
            let mut versions=Vec::new();
            for entry in std::fs::read_dir(local)? {
                let entry=entry?;let name=entry.file_name();let Some(name)=name.to_str().and_then(|s|s.strip_prefix("app-"))else{continue;};
                let Some(version)=name.split('.').map(|s|s.parse::<u32>().ok()).collect::<Option<Vec<_>>>()else{continue;};
                let exe=entry.path().join("Discord.exe");if exe.is_file(){versions.push((version,exe));}
            }
            let (_,exe)=versions.into_iter().max_by(|a,b|a.0.cmp(&b.0)).ok_or_else(||io::Error::other("Discord не найден."))?;
            Command::new(exe).args(["--proxy-server=http://127.0.0.1:17890","--disable-quic"]).creation_flags(0x08000000).spawn()?;
        }else{
            // The supplied, existing helper safely handles temporary Windows proxy settings.
            let script=checked_file(root,"Desktop.ps1")?;
            let current=std::env::current_exe()?;
            Command::new(powershell()?).args(["-NoProfile","-File"]).arg(script).arg("-ExpectedOwner")
                .arg(std::process::id().to_string()).env("LUMINARY_APP_PATH",current)
                .current_dir(root).creation_flags(0x08000000).spawn()?;
        }
        Ok(())
    }
}
#[cfg(windows)]
pub use native::*;

#[cfg(not(windows))]
pub struct ProxyGuard;
#[cfg(not(windows))]
impl ProxyGuard {pub fn enable()->io::Result<Self>{Err(io::Error::other("Только Windows"))}pub fn disable(&mut self)->io::Result<()>{Ok(())}}
#[cfg(not(windows))]
pub struct Voice;
#[cfg(not(windows))]
impl Voice {pub fn start(_: &Path)->io::Result<Self>{Err(io::Error::other("Только Windows"))}pub fn exit_code(&self)->Option<u32>{Some(1)}pub fn stop(&self)->io::Result<()>{Ok(())}}
#[cfg(not(windows))]
pub fn voice_available(_: &Path)->bool{false}
#[cfg(not(windows))]
pub fn backdrop(_: &eframe::CreationContext<'_>)->bool{false}
#[cfg(not(windows))]
pub fn launch_discord(_: &Path,_:bool)->io::Result<()>{Err(io::Error::other("Только Windows"))}
