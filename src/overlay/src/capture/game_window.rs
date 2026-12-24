//! Track process lifetime independently of focus and character selection.
use super::{client_target, WindowTarget};
use windows::{
    core::PWSTR,
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_NAME_FORMAT,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        },
        UI::WindowsAndMessaging::{
            GetAncestor, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
            GA_ROOTOWNER,
        },
    },
};

struct Process {
    id: u32,
    handle: HANDLE,
}

impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

fn client_image(path: &[u16]) -> bool {
    let name = path
        .rsplit(|&c| c == b'\\' as u16 || c == b'/' as u16)
        .next()
        .unwrap_or_default();
    String::from_utf16_lossy(name).eq_ignore_ascii_case("Diablo IV.exe")
}

impl Process {
    fn game(id: u32) -> Option<Self> {
        unsafe {
            let handle = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                id,
            )
            .ok()?;
            let process = Self { id, handle };
            let mut path = vec![0u16; 32768];
            let mut len = path.len() as u32;
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_FORMAT(0),
                PWSTR(path.as_mut_ptr()),
                &mut len,
            )
            .ok()?;
            client_image(&path[..len as usize]).then_some(process)
        }
    }

    fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle, 0) == WAIT_TIMEOUT }
    }
}

#[derive(Default)]
pub(crate) struct GameWindows(Option<Process>);

impl GameWindows {
    pub(crate) fn take_exit(&mut self) -> bool {
        if self
            .0
            .as_ref()
            .is_some_and(|p| unsafe { WaitForSingleObject(p.handle, 0) == WAIT_OBJECT_0 })
        {
            self.0 = None;
            return true;
        }
        false
    }

    pub(crate) fn foreground(&mut self) -> Option<WindowTarget> {
        let hwnd = unsafe { GetForegroundWindow() };
        self.target(hwnd)
    }

    pub(super) fn target(&mut self, hwnd: HWND) -> Option<WindowTarget> {
        unsafe {
            if hwnd.0.is_null()
                || !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
                || GetAncestor(hwnd, GA_ROOTOWNER) != hwnd
            {
                return None;
            }
            let mut pid = 0;
            if GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 || pid == 0 {
                return None;
            }
            if !self.0.as_ref().is_some_and(|p| p.id == pid) {
                // A different foreground application must not evict the game.
                self.0 = Some(Process::game(pid)?);
            }
            let target = client_target(hwnd)?;
            let mut current = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut current));
            (current == pid && self.0.as_ref()?.alive()).then_some(target)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_game_client_basename_is_accepted() {
        for (name, ok) in [
            (r"Games\Diablo IV\Diablo IV.exe", true),
            ("DIABLO IV.EXE", true),
            ("Diablo IV Launcher.exe", false),
            ("OtherDiablo IV.exe", false),
            ("Diablo IV.exe.bak", false),
            (r"Diablo IV.exe\browser.exe", false),
        ] {
            assert_eq!(client_image(&name.encode_utf16().collect::<Vec<_>>()), ok);
        }
        assert!(Process::game(std::process::id()).is_none());
    }
    #[test]
    fn process_exit_is_consumed_once() {
        use windows::Win32::System::Threading::{CreateEventW, SetEvent};
        unsafe {
            let handle = CreateEventW(None, true, false, None).unwrap();
            let mut windows = GameWindows(Some(Process { id: 1, handle }));
            assert!(!windows.take_exit());
            assert!(windows.target(HWND::default()).is_none());
            assert!(windows.0.as_ref().unwrap().alive());
            SetEvent(handle).unwrap();
            assert!(windows.take_exit());
            assert!(!windows.take_exit());
        }
    }
}
