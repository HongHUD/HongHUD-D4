//! Track process lifetime independently of focus and character selection.
use super::{client_target, WindowTarget};
use std::time::Duration;
use windows::{
    core::PWSTR,
    Win32::{
        Foundation::{
            CloseHandle, HANDLE, HWND, LPARAM, WAIT_EVENT, WAIT_FAILED, WAIT_OBJECT_0,
            WAIT_TIMEOUT, WPARAM,
        },
        System::Threading::{
            GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
            PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        },
        UI::{
            Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
            WindowsAndMessaging::{
                GetAncestor, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
                IsWindowVisible, MsgWaitForMultipleObjectsEx, PostThreadMessageW,
                EVENT_SYSTEM_FOREGROUND, GA_ROOTOWNER, MWMO_INPUTAVAILABLE, QS_ALLINPUT,
                WINEVENT_OUTOFCONTEXT, WM_NULL,
            },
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
    // A submit-time foreground check can discover a different live client
    // before the next capture tick. Report that boundary exactly once.
    replaced: bool,
    other: Option<(HWND, Process)>,
    wake: ForegroundWake,
}

#[derive(Default)]
struct ForegroundWake(HWINEVENTHOOK);

impl Drop for ForegroundWake {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // The hook is owned and released by the message-pump thread.
            unsafe {
                let _ = UnhookWinEvent(self.0);
            }
        }
    }
}

// Out-of-context events run on the registering thread. Never retain a
// callback HWND or use a notification as capture or presentation evidence.
unsafe extern "system" fn focus_changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let _ = PostThreadMessageW(GetCurrentThreadId(), WM_NULL, WPARAM(0), LPARAM(0));
}

impl GameWindows {
    pub(crate) fn watch() -> Self {
        // SAFETY: static callback, foreground changes only, no code in other
        // processes. The overlay has already created the thread message queue.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(focus_changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        Self {
            wake: ForegroundWake(hook),
            ..Self::default()
        }
    }

    /// Only for the waiting path. Hotkeys, tray messages, focus and process
    /// exit can wake the ordinary loop before its next desktop mailbox poll.
    pub(crate) fn wait_for_change(&self, timeout: Duration) -> WAIT_EVENT {
        let fallback = Duration::from_millis(60);
        let timeout = if self.wake.0.is_invalid() {
            timeout.min(fallback)
        } else {
            timeout
        };
        let ms = timeout.as_micros().div_ceil(1000).min(120) as u32;
        let process = self.game.as_ref().map(|p| p.handle);
        // SAFETY: the optional game handle stays open throughout the wait.
        // poll_events drains the same thread queue before the next wait.
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(process.as_slice()),
                ms,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if result == WAIT_FAILED {
            std::thread::sleep(timeout.min(fallback));
        }
        result
    }

    fn take_exit(&mut self) -> bool {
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
        let target = self.target(unsafe { GetForegroundWindow() });
        // Reject a pending submission or snapshot even if a replacement
        // client reused the same HWND, origin and dimensions.
        target.filter(|_| !self.replaced)
    }

    /// Check the old process handle before resolving a possibly reused PID.
    /// A new HWND owned by the same process changes only the capture target.
    pub(crate) fn poll_foreground(&mut self) -> (Option<WindowTarget>, bool) {
        self.poll_target(unsafe { GetForegroundWindow() })
    }

    fn poll_target(&mut self, hwnd: HWND) -> (Option<WindowTarget>, bool) {
        let exited = self.take_exit();
        let target = self.target(hwnd);
        let replaced = std::mem::take(&mut self.replaced);
        (target, exited || replaced)
    }

    fn bind_game(&mut self, process: Process) {
        self.replaced |= self.game.replace(process).is_some();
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
            self.bind_game(process);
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
    #[ignore = "Windows foreground event registration and message queue"]
    fn waiting_observes_pending_messages_and_process_exit_without_taking_either() {
        use windows::Win32::{
            System::Threading::CreateEventW,
            UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_NOREMOVE, PM_REMOVE, WM_APP},
        };
        // Only use this test thread's own queue and a local event. Do not
        // change foreground, create game input or dispatch a real hotkey.
        unsafe {
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_NOREMOVE);
            let mut windows = GameWindows::watch();
            assert!(!windows.wake.0.is_invalid());
            let id = WM_APP + 61;
            PostThreadMessageW(GetCurrentThreadId(), id, WPARAM(0), LPARAM(0)).unwrap();
            assert!(PeekMessageW(&mut msg, HWND::default(), id, id, PM_NOREMOVE).as_bool());
            let start = std::time::Instant::now();
            assert_eq!(
                windows.wait_for_change(Duration::from_millis(120)),
                WAIT_OBJECT_0
            );
            let message = start.elapsed();
            assert!(PeekMessageW(&mut msg, HWND::default(), id, id, PM_REMOVE).as_bool());
            assert!(!windows.take_exit());
            let handle = CreateEventW(None, true, true, None).unwrap();
            windows.game = Some(Process { id: 1, handle });
            let start = std::time::Instant::now();
            assert_eq!(
                windows.wait_for_change(Duration::from_millis(120)),
                WAIT_OBJECT_0
            );
            let exit = start.elapsed();
            assert!(windows.take_exit());
            assert!(!windows.take_exit());
            eprintln!("waiting wake: message={message:?} exit={exit:?}");
        }
    }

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

    #[test]
    fn replacement_is_reported_once_even_if_the_previous_client_was_alive() {
        use windows::Win32::System::Threading::{CreateEventW, SetEvent};
        let process = |id| Process {
            id,
            handle: unsafe { CreateEventW(None, true, false, None) }.unwrap(),
        };
        let mut windows = GameWindows::default();
        let away = HWND::default();
        windows.bind_game(process(1));
        assert_eq!(windows.poll_target(away), (None, false));
        assert_eq!(windows.poll_target(away), (None, false));
        windows.bind_game(process(2));
        assert_eq!(windows.poll_target(away), (None, true));
        assert_eq!(windows.poll_target(away), (None, false));
        let current = windows.game.as_ref().unwrap();
        assert_eq!(current.id, 2);
        unsafe { SetEvent(current.handle) }.unwrap();
        assert_eq!(windows.poll_target(away), (None, true));
        assert!(windows.game.is_none());
        assert_eq!(windows.poll_target(away), (None, false));
    }
}
