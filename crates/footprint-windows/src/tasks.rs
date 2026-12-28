use chrono::{DateTime, TimeZone, Utc};
use footprint_core::{ScheduledTaskInfo, TaskState};
use windows::Win32::System::Com::{CoInitializeEx, CoCreateInstance, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::TaskScheduler::{
    CLSID_CTaskScheduler, ITaskFolder, ITaskFolderCollection, IRegisteredTask, IRegisteredTaskCollection,
    ITaskDefinition, IRegistrationInfo, IActionCollection, IExecAction, TASK_STATE_DISABLED, TASK_STATE_QUEUED,
    TASK_STATE_READY, TASK_STATE_RUNNING, TASK_STATE_UNKNOWN, TASK_ACTION_EXEC,
};
use windows::Win32::System::Variant::VARIANT;
use windows_core::BSTR;

pub fn get_scheduled_tasks() -> Vec<ScheduledTaskInfo> {
    let mut out = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let service: windows::Win32::System::TaskScheduler::ITaskService =
            match CoCreateInstance::<_, windows::Win32::System::TaskScheduler::ITaskService>(
                &CLSID_CTaskScheduler,
                None,
                CLSCTX_INPROC_SERVER,
            ) {
                Ok(s) => s,
                Err(_) => {
                    CoUninitialize();
                    return out;
                }
            };

        let empty = VARIANT::default();
        let _ = service.Connect(&empty, &empty, &empty, &empty);

        let root_path = BSTR::from("\\");
        if let Ok(root) = service.GetFolder(&root_path) {
            collect_folder(&root, &mut out);
        }
        CoUninitialize();
    }
    out
}

fn collect_folder(folder: &ITaskFolder, out: &mut Vec<ScheduledTaskInfo>) {
    // Tasks
    if let Ok(coll) = unsafe { folder.GetTasks(0) } {
        if let Ok(count) = unsafe { coll.Count() } {
            for i in 0..count {
                let mut v = VARIANT::default();
                unsafe {
                    v.Anonymous.Anonymous.vt = windows::Win32::System::Variant::VT_I4;
                    v.Anonymous.Anonymous.Anonymous.lVal = i + 1; // 1-based
                }
                if let Ok(task) = unsafe { coll.get_Item(&v) } {
                    if let Some(info) = task_to_info(&task) {
                        out.push(info);
                    }
                }
            }
        }
    }
    // Subfolders
    if let Ok(folders) = unsafe { folder.GetFolders(0) } {
        if let Ok(count) = unsafe { folders.Count() } {
            for i in 0..count {
                let mut v = VARIANT::default();
                unsafe {
                    v.Anonymous.Anonymous.vt = windows::Win32::System::Variant::VT_I4;
                    v.Anonymous.Anonymous.Anonymous.lVal = i + 1;
                }
                if let Ok(sub) = unsafe { folders.get_Item(&v) } {
                    collect_folder(&sub, out);
                }
            }
        }
    }
}

fn task_to_info(task: &IRegisteredTask) -> Option<ScheduledTaskInfo> {
    unsafe {
        let name = task.Name().ok()?.to_string();
        let path = task.Path().ok()?.to_string();
        let state = match task.State().ok()? {
            TASK_STATE_DISABLED => TaskState::Disabled,
            TASK_STATE_QUEUED => TaskState::Queued,
            TASK_STATE_READY => TaskState::Ready,
            TASK_STATE_RUNNING => TaskState::Running,
            _ => TaskState::Unknown,
        };
        let mut author = None;
        let mut description = None;
        let mut actions = Vec::new();
        if let Ok(def) = task.Definition() {
            if let Ok(info) = def.RegistrationInfo() {
                let mut b = BSTR::default();
                if info.Author(&mut b).is_ok() && !b.is_empty() {
                    author = Some(b.to_string());
                }
                let mut b = BSTR::default();
                if info.Description(&mut b).is_ok() && !b.is_empty() {
                    description = Some(b.to_string());
                }
            }
            if let Ok(ac) = def.Actions() {
                let mut c = 0i32;
                let _ = ac.Count(&mut c);
                for j in 0..c {
                    if let Ok(a) = ac.get_Item(j) {
                        let mut ty = windows::Win32::System::TaskScheduler::TASK_ACTION_TYPE(0);
                        let _ = a.Type(&mut ty);
                        if ty == TASK_ACTION_EXEC {
                            if let Ok(exec) = a.cast::<IExecAction>() {
                                let mut b = BSTR::default();
                                if exec.Path(&mut b).is_ok() && !b.is_empty() {
                                    actions.push(b.to_string());
                                } else {
                                    actions.push(format!("exec (action {})", j));
                                }
                            } else {
                                actions.push(format!("exec (action {})", j));
                            }
                        } else {
                            actions.push(format!("action type {}", ty.0));
                        }
                    }
                }
            }
        }
        let last_run = task.LastRunTime().ok().and_then(filetime_to_utc);
        let next_run = task.NextRunTime().ok().and_then(filetime_to_utc);

        Some(ScheduledTaskInfo {
            name,
            path,
            state,
            author,
            description,
            last_run,
            next_run,
            actions,
        })
    }
}

fn filetime_to_utc(v: f64) -> Option<DateTime<Utc>> {
    // COM date is days since 1899-12-30. Convert.
    if v <= 0.0 { return None; }
    // OLE automation date to unix timestamp
    let unix_days = v - 25569.0; // 1970-01-01
    let secs = (unix_days * 86400.0) as i64;
    Utc.timestamp_opt(secs, 0).single()
}
