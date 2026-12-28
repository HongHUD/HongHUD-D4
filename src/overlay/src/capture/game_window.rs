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
    fn identify(id: u32) -> Option<(Self, bool)> {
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
            Some((process, client_image(&path[..len as usize])))
        }
    }

    fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle, 0) == WAIT_TIMEOUT }
    }
}

#[derive(Default)]
pub(crate) struct GameWindows {
    game: Option<Process>,
    other: Option<(HWND, Process)>,
}

impl GameWindows {
    pub(crate) fn take_exit(&mut self) -> bool {
        if self
            .game
            .as_ref()
            .is_some_and(|p| unsafe { WaitForSingleObject(p.handle, 0) == WAIT_OBJECT_0 })
        {
            self.game = None;
            return true;
        }
        false
    }

    pub(crate) fn foreground(&mut self) -> Option<WindowTarget> {
        let hwnd = unsafe { GetForegroundWindow() };
        self.target(hwnd)
    }

    // A non-game foreground window can remain active for many polls. Keep one
    // verified handle, never a PID alone or a failed image query. The game
    // handle remains independently observable while another app has focus.
    fn same_other(&self, hwnd: HWND, pid: u32) -> bool {
        self.other.as_ref().is_some_and(|(window, process)| {
            *window == hwnd && process.id == pid && process.alive()
        })
    }

    fn game_process(&mut self, hwnd: HWND, pid: u32) -> Option<&Process> {
        if self.same_other(hwnd, pid) {
            crate::telemetry::count("foreground_other_reused");
            return None;
        }
        self.other = None;
        if !self.game.as_ref().is_some_and(|p| p.id == pid) {
            let _query = crate::telemetry::span("foreground_image_query");
            let (process, is_game) = Process::identify(pid)?;
            if !is_game {
                self.other = Some((hwnd, process));
                return None;
            }
            self.game = Some(process);
        }
        self.game.as_ref()
    }

    pub(super) fn target(&mut self, hwnd: HWND) -> Option<WindowTarget> {
        unsafe {
            if hwnd.0.is_null()
                || !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
                || GetAncestor(hwnd, GA_ROOTOWNER) != hwnd
            {
                self.other = None;
                return None;
            }
            let mut pid = 0;
            if GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 || pid == 0 {
                self.other = None;
                return None;
            }
            let game = self.game_process(hwnd, pid)?;
            let target = client_target(hwnd)?;
            let mut current = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut current));
            (current == pid && game.alive()).then_some(target)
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
        assert!(!Process::identify(std::process::id()).unwrap().1);
    }

    #[test]
    fn non_game_lookup_requires_a_live_window_identity() {
        use windows::Win32::System::Threading::CreateEventW;
        let mut windows = GameWindows::default();
        let pid = std::process::id();
        let window = HWND(std::ptr::dangling_mut());
        assert!(windows.game_process(window, pid).is_none());
        assert!(windows.same_other(window, pid));
        assert!(!windows.same_other(HWND::default(), pid));
        assert!(!windows.same_other(window, 0));

        // A signalled handle must force a new lookup even for the same IDs.
        let handle = unsafe { CreateEventW(None, true, true, None) }.unwrap();
        windows.other = Some((window, Process { id: pid, handle }));
        assert!(!windows.same_other(window, pid));
        assert!(windows.game_process(window, pid).is_none());
        assert!(windows.same_other(window, pid));
        assert!(windows.game_process(window, 0).is_none());
        assert!(windows.other.is_none());
        assert!(windows.game_process(window, pid).is_none());
        assert!(windows.target(HWND::default()).is_none());
        assert!(windows.other.is_none());
    }

    #[test]
    #[ignore = "release cost of process identity checks on the test process"]
    fn non_game_identity_cost() {
        use std::time::Instant;
        use windows::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetCurrentThread, GetThreadTimes},
        };
        fn cpu_us() -> u64 {
            let mut created = FILETIME::default();
            let mut exited = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            unsafe {
                GetThreadTimes(
                    GetCurrentThread(),
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user,
                )
                .unwrap();
            }
            let ticks =
                |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
            (ticks(kernel) + ticks(user)) / 10
        }

        // Measure only the identity check after a foreground PID was obtained.
        // The window key is never passed to the OS. No game or capture required.
        let pid = std::process::id();
        let window = HWND::default();
        const N: usize = 200_000;
        for mode in "ABBABAAB".chars() {
            let mut windows = GameWindows::default();
            let mut samples = Vec::with_capacity(N);
            let cpu = cpu_us();
            for _ in 0..N {
                let start = Instant::now();
                if mode == 'A' {
                    assert!(!Process::identify(pid).unwrap().1);
                } else {
                    assert!(windows.game_process(window, pid).is_none());
                }
                samples.push(start.elapsed().as_nanos());
            }
            let elapsed = cpu_us() - cpu;
            samples.sort_unstable();
            eprintln!(
                "identity {mode} n={N} p50_ns={} p95_ns={} thread_us={elapsed}",
                samples[N / 2 - 1],
                samples[N * 95 / 100 - 1]
            );
        }
    }

    #[test]
    fn process_exit_is_consumed_once() {
        use windows::Win32::System::Threading::{CreateEventW, SetEvent};
        unsafe {
            let handle = CreateEventW(None, true, false, None).unwrap();
            let mut windows = GameWindows {
                game: Some(Process { id: 1, handle }),
                ..Default::default()
            };
            assert!(!windows.take_exit());
            assert!(windows.target(HWND::default()).is_none());
            assert!(windows.game.as_ref().unwrap().alive());
            assert!(windows
                .game_process(HWND::default(), std::process::id())
                .is_none());
            SetEvent(handle).unwrap();
            assert!(windows.take_exit());
            assert!(!windows.take_exit());
            assert!(windows.other.as_ref().unwrap().1.alive());
        }
    }
}
