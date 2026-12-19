//! Windows 平台辅助：隐藏控制台窗口、Job Object、窗口矩形。

use tokio::process::Command;

#[cfg(windows)]
pub fn hide_console(cmd: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn hide_console(_cmd: &mut Command) {}

#[cfg(windows)]
pub mod job {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
    };

    pub struct JobHandle {
        handle: HANDLE,
    }

    impl JobHandle {
        pub fn create_kill_on_close() -> Option<Self> {
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(handle);
                    return None;
                }
                Some(Self { handle })
            }
        }

        /// 按进程号加入作业对象（异步子进程不暴露原始句柄时使用）。
        pub fn assign_pid(&self, pid: u32) -> bool {
            unsafe {
                let process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
                if process.is_null() {
                    return false;
                }
                let ok = AssignProcessToJobObject(self.handle, process) != 0;
                CloseHandle(process);
                ok
            }
        }

        /// 强制结束作业内的全部进程（mpv 及其子进程）。
        pub fn terminate(&self, exit_code: u32) -> bool {
            unsafe { TerminateJobObject(self.handle, exit_code) != 0 }
        }

        pub fn raw(&self) -> HANDLE {
            self.handle
        }
    }

    impl Drop for JobHandle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }

    // 作业句柄只在进程间传递，不涉及线程亲和性；句柄本身可跨线程使用。
    unsafe impl Send for JobHandle {}
    unsafe impl Sync for JobHandle {}
}

#[cfg(windows)]
pub mod window {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, SetWindowPos,
        SWP_NOACTIVATE, SWP_NOZORDER,
    };

    /// 按进程号查找第一个可见顶层窗口句柄。
    fn hwnd_for_pid(pid: u32) -> Option<HWND> {
        unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
            unsafe {
                let target = lparam as *mut (u32, Option<HWND>);
                let mut window_pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut window_pid);
                if window_pid == (*target).0 && IsWindowVisible(hwnd) != 0 {
                    (*target).1 = Some(hwnd);
                    return 0;
                }
                1
            }
        }

        let mut state: (u32, Option<HWND>) = (pid, None);
        unsafe {
            EnumWindows(Some(callback), &mut state as *mut _ as LPARAM);
        }
        state.1
    }

    /// 按进程号查找第一个可见顶层窗口的矩形。
    pub fn rect_for_pid(pid: u32) -> Option<(i32, i32, i32, i32)> {
        let hwnd = hwnd_for_pid(pid)?;
        let mut rect: RECT = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetWindowRect(hwnd, &mut rect) };
        if ok == 0 {
            return None;
        }
        Some((
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        ))
    }

    /// 移动/缩放指定进程的播放窗口（不改 Z 序、不抢焦点）。
    pub fn set_rect_for_pid(pid: u32, x: i32, y: i32, width: i32, height: i32) -> bool {
        let Some(hwnd) = hwnd_for_pid(pid) else {
            return false;
        };
        let ok = unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                x,
                y,
                width.max(1),
                height.max(1),
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        ok != 0
    }
}

#[cfg(not(windows))]
pub mod window {
    pub fn rect_for_pid(_pid: u32) -> Option<(i32, i32, i32, i32)> {
        None
    }

    pub fn set_rect_for_pid(_pid: u32, _x: i32, _y: i32, _width: i32, _height: i32) -> bool {
        false
    }
}
