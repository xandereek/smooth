//! Being started the moment the user signs in. Explorer gets to the programs of its Run key a minute after the desktop is there; the
//! task scheduler starts its own together with Explorer. Every user may have such a task for themselves, without an administrator.
use windows::core::*;
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::System::Com::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;

/// A task that is there.
#[derive(Clone, Debug, PartialEq)]
pub struct Logon {
    pub program: String,
    /// Nobody has switched it off in the task scheduler.
    pub on: bool,
}

/// The tasks of all users lie side by side, so each has the number of its account in the name.
pub fn name(app: &str) -> String {
    format!("{app}-{}", crate::util::own_sid().unwrap_or_default())
}

fn folder() -> Result<ITaskFolder> {
    unsafe {
        // Whoever asks may have it already, in whatever way.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        s.Connect(&none, &none, &none, &none)?;
        s.GetFolder(&BSTR::from("\\"))
    }
}
/// Waits for a service, so not for the interface while the computer starts.
pub fn read(name: &str) -> Option<Logon> {
    unsafe {
        let t = folder().ok()?.GetTask(&BSTR::from(name)).ok()?;
        let action: IExecAction = t.Definition().ok()?.Actions().ok()?.get_Item(1).ok()?.cast().ok()?;
        let mut program = BSTR::new();
        action.Path(&mut program).ok()?;
        Some(Logon { program: program.to_string().trim_matches('"').into(), on: t.Enabled().ok()? != VARIANT_BOOL(0) })
    }
}
pub fn write(name: &str, program: &str, about: &str) -> Result<()> {
    let user = crate::util::own_sid().unwrap_or_default();
    let none = VARIANT::default();
    unsafe { folder()?.RegisterTask(&BSTR::from(name), &BSTR::from(task(&user, program, about)), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none)? };
    Ok(())
}
pub fn remove(name: &str) -> Result<()> {
    unsafe { folder()?.DeleteTask(&BSTR::from(name), 0) }
}

/// What the scheduler is told. Without these words it would wait for the mains, end us after three days, and give us less of the
/// computer than others. More than priority 2 is for administrators, and so is a task for whoever signs in.
fn task(user: &str, program: &str, about: &str) -> String {
    let text = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (program, about) = (text(program), text(about));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>{about}</Description></RegistrationInfo>
<Triggers><LogonTrigger><UserId>{user}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowHardTerminate>false</AllowHardTerminate><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>2</Priority></Settings>
<Actions Context="Author"><Exec><Command>"{program}"</Command></Exec></Actions>
</Task>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_signs_in_its_name_does_not_break_the_task() {
        let t = task("S-1-5-21-7", r"C:\R&D <new>\smooth.exe", "Start");
        assert!(t.contains(r#"<Command>"C:\R&amp;D &lt;new&gt;\smooth.exe"</Command>"#), "{t}");
        assert_eq!(t.matches("<UserId>S-1-5-21-7</UserId>").count(), 2, "only for this user");
    }
    /// Under a name of its own: the one that starts Smooth stays as it is.
    #[test]
    #[ignore = "makes a task in the scheduler of Windows, and removes it"]
    fn a_task_can_be_made_read_and_removed() {
        let (name, a, b) = (name("SmoothTest"), r"C:\R&D\a.exe", r"C:\With space\b.exe");
        for program in [a, b] {
            write(&name, program, "Test").unwrap();
            assert_eq!(read(&name), Some(Logon { program: program.into(), on: true }));
        }
        remove(&name).unwrap();
        assert_eq!(read(&name), None);
        assert!(remove(&name).is_err());
    }
}
