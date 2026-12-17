//! Список переходов из Foxray. Команды передаются событиями текущей сессии Windows.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
};
const TASKS: [(&str, &str); 4] = [
    ("Открыть настройки", "show"),
    ("Показать / скрыть модель", "visible"),
    ("Включить / выключить микрофон", "mute"),
    ("Выйти из Vively", "exit"),
];

pub fn argument() -> &'static str {
    let arg = std::env::args_os().nth(1).unwrap_or_default();
    TASKS
        .iter()
        .find(|(_, key)| arg == std::ffi::OsStr::new(&format!("--{key}")))
        .map_or("show", |v| v.1)
}

fn name(key: &str) -> Vec<u16> {
    crate::model::wide(&format!(
        "Local\\Vively.{}.{key}",
        if cfg!(test) { "test" } else { "task" }
    ))
}
pub fn send(key: &str) -> bool {
    unsafe {
        let handle = OpenEventW(EVENT_MODIFY_STATE, 0, name(key).as_ptr());
        if handle.is_null() {
            return false;
        }
        let event = OwnedHandle::from_raw_handle(handle);
        SetEvent(event.as_raw_handle()) != 0
    }
}
pub struct Commands(Vec<(&'static str, OwnedHandle)>);
impl Commands {
    pub fn new() -> Result<Self, String> {
        let mut events = vec![];
        for (_, key) in TASKS {
            unsafe {
                let handle = CreateEventW(std::ptr::null(), 0, 0, name(key).as_ptr());
                if handle.is_null() {
                    return Err(std::io::Error::last_os_error().to_string());
                }
                events.push((key, OwnedHandle::from_raw_handle(handle)));
            }
        }
        Ok(Self(events))
    }
    pub fn pending(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.0.iter().filter_map(|(key, event)| unsafe {
            (WaitForSingleObject(event.as_raw_handle(), 0) == 0).then_some(*key)
        })
    }
}
struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            windows::Win32::System::Com::CoUninitialize();
        }
    }
}
use windows::core::{Interface, HSTRING, PROPVARIANT};
use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink,
};

pub fn set_tasks(exe: &std::path::Path) -> windows::core::Result<()> {
    let exe = HSTRING::from(exe);
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _com = Com;
        let list: ICustomDestinationList =
            CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        let mut slots = 0u32;
        let _removed: IObjectArray = list.BeginList(&mut slots)?;
        let coll: IObjectCollection =
            CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        for (i, (title, key)) in TASKS.into_iter().enumerate() {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&exe)?;
            link.SetIconLocation(&exe, -101 - i as i32)?;
            link.SetArguments(&HSTRING::from(format!("--{key}").as_str()))?;

            let store: IPropertyStore = link.cast()?;
            store.SetValue(&PKEY_Title, &PROPVARIANT::from(title))?;
            store.Commit()?;
            coll.AddObject(&link)?;
        }
        let arr: IObjectArray = coll.cast()?;
        list.AddUserTasks(&arr)?;
        if cfg!(test) {
            list.AbortList()
        } else {
            list.CommitList()
        }
    }
}
