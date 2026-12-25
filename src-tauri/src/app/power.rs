//! Windows efficiency mode (EcoQoS) while no window is open: the engine then runs
//! on the efficient cores at low clock speeds. Electron did this for its hidden
//! page. The priority is only lowered to "below normal", not to "idle" as Task
//! Manager's own efficiency mode does: next to a game that uses every core, an idle
//! process may not get to run, and then the watch pings would stop.

pub fn set_efficient(on: bool) {
    #[cfg(windows)]
    if let Err(err) = apply(on) {
        super::logs::note("power", format!("efficiency mode: {err}"));
    }
    #[cfg(not(windows))]
    let _ = on;
}

#[cfg(windows)]
fn apply(on: bool) -> std::io::Result<()> {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
        BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_STATE,
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        // An empty mask hands the decision back to Windows.
        ControlMask: if on {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
        StateMask: if on {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };
    let priority = if on {
        BELOW_NORMAL_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    // SAFETY: both calls get this process' own pseudo handle; `state` outlives the
    // call and its size is passed along.
    let ok = unsafe {
        let process = GetCurrentProcess();
        SetProcessInformation(
            process,
            ProcessPowerThrottling,
            std::ptr::from_ref(&state).cast(),
            std::mem::size_of_val(&state) as u32,
        ) != 0
            && SetPriorityClass(process, priority) != 0
    };
    if ok {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
