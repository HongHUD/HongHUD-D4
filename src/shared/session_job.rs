//! The overlay joins before reading any command or creating its window. If
//! the desktop died before OpenJobObjectW the open fails. If it dies while
//! we attach, closing our temporary handle closes the job and ends this process.
use crate::session::InstanceId;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows::{
    core::HSTRING,
    Win32::System::{
        JobObjects::{AssignProcessToJobObject, OpenJobObjectW},
        SystemServices::JOB_OBJECT_ASSIGN_PROCESS,
        Threading::GetCurrentProcess,
    },
};

pub fn join(id: InstanceId) -> std::io::Result<()> {
    let name = HSTRING::from(id.job_name());
    // SAFETY: OpenJobObjectW returns a new, non-inheritable handle. Keep it
    // live through assignment only. GetCurrentProcess is a borrowed pseudo-handle.
    unsafe {
        let job = OpenJobObjectW(JOB_OBJECT_ASSIGN_PROCESS, false, &name)?;
        let _temporary = OwnedHandle::from_raw_handle(job.0);
        AssignProcessToJobObject(job, GetCurrentProcess())?;
    }
    Ok(())
}
