// SPDX-License-Identifier: MIT
//! Normal CLBB entry point. Never starts or resumes a runtime before invocation.
mod shader_cache;
mod art_cache;
mod diagnostics;
mod launch_scope;
mod release_name;
#[cfg(target_os = "linux")]
mod prepare;
#[cfg(target_os = "linux")]
mod account_desktop;
#[cfg(target_os = "linux")]
mod apk_set;
use std::{env, fs::{self, File, OpenOptions}, io, path::PathBuf};
#[cfg(target_os = "linux")]
use std::{os::{fd::AsRawFd, unix::process::CommandExt}, process::Command};

#[cfg(target_os = "linux")]
fn monotonic_ns() -> io::Result<u64> {
    #[repr(C)]
    struct Timespec { seconds: i64, nanoseconds: i64 }
    unsafe extern "C" {
        fn clock_gettime(clock: i32, value: *mut Timespec) -> i32;
    }
    // Clock starts before filesystem, environment setup, shell helpers or runtime.
    let mut timestamp = Timespec { seconds: 0, nanoseconds: 0 };
    if unsafe { clock_gettime(1, &mut timestamp) } != 0 { return Err(io::Error::last_os_error()); }
    Ok(timestamp.seconds as u64 * 1_000_000_000 + timestamp.nanoseconds as u64)
}

#[cfg(target_os = "linux")]
enum RuntimeExit { Closed, Update, Restart }

#[cfg(target_os = "linux")]
fn launch(failure_scope: &mut Option<launch_scope::Context>) -> io::Result<()> {
    unsafe extern "C" { fn flock(fd: i32, operation: i32) -> i32; }
    let mut start_ns = monotonic_ns()?;
    let root = runtime_root()?;
    let state = env::var_os("CLBB_STATE_ROOT").map(PathBuf::from).unwrap_or_else(||root.clone());
    if !state.join("game/base.apk").is_file() {
        let mut command=Command::new(root.join("bin/clbb-manager"));
        let status=command.arg("--first-run").env("CLBB_ROOT",&root).env("CLBB_STATE_ROOT",&state).status()?;
        if status.code()==Some(2){return Ok(());}
        if !status.success(){return Err(io::Error::other("Game setup failed"));}
    }
    fs::create_dir_all(state.join("logs"))?;
    let logs = state.join("logs").canonicalize()?;
    let lock = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(logs.join("clbb-launch.lock"))?;
    if unsafe { flock(lock.as_raw_fd(), 2 | 4) } != 0 {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "CLBB is already running"));
    }
    let mut restarts = std::collections::VecDeque::new();
    loop {
        match run_once(&root, &state, &logs, start_ns, failure_scope)? {
            RuntimeExit::Closed => return Ok(()),
            RuntimeExit::Update => {
                drop(lock);
                return update_window(&root, &state);
            }
            RuntimeExit::Restart => {
                start_ns = monotonic_ns()?;
                if !allow_restart(&mut restarts, start_ns) {
                    return Err(io::Error::other("Игра запросила слишком много перезапусков за минуту"));
                }
            }
        }
    }
}

fn allow_restart(recent: &mut std::collections::VecDeque<u64>, now: u64) -> bool {
    while recent.front().is_some_and(|&last| now.saturating_sub(last) >= 60_000_000_000) {
        recent.pop_front();
    }
    if recent.len() >= 5 { return false; }
    recent.push_back(now);
    true
}

#[cfg(target_os = "linux")]
fn run_once(root: &std::path::Path, state: &std::path::Path, logs: &std::path::Path,
            start_ns: u64, failure_scope: &mut Option<launch_scope::Context>) -> io::Result<RuntimeExit> {
    unsafe extern "C" { fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32; }
    let run = logs.join(format!("qemu-launch-{}-{}", start_ns, std::process::id()));
    fs::create_dir(&run)?;
    let mut output = File::create(run.join("runtime.log"))?;
    // Imported compiled artifacts stay on disk; launch clock already started.
    use std::io::Write;
    if env::var("CLBB_MANAGED_INSTALL").as_deref() == Ok("1") && root.join("distribution/art-key").is_file() {
        if let Some(install) = env::var_os("CLBB_INSTALL_ROOT") {
            if let Err(error) = art_cache::prepare(&root, std::path::Path::new(&install)) {
                let _ = writeln!(output, "[CLBB ART] Using release-local components: {error}");
            }
        }
    }
    let migration = std::time::Instant::now();
    if env::var("CLBB_MANAGED_INSTALL").as_deref()!=Ok("1") {
    match shader_cache::import(std::path::Path::new("/tmp/atl_cache/com.mobile.legends/UnityShaderCache"), &state.join("data/base.apk_/cache/com.mobile.legends")) {
        Ok(value) => { let _ = writeln!(output,"[CLBB shader cache migration] files={} bytes={} elapsed_us={}",value.files,value.bytes,migration.elapsed().as_micros()); }
        Err(error) => { let _ = writeln!(output,"[CLBB shader cache migration] skipped: {error}"); }
    }
    }
    let mut command = Command::new(root.join("run-mlbb.sh"));
    // Guest crash dumps and relative diagnostics belong to this launch.
    command.current_dir(&run).args(env::args_os().skip(1)).env("GDK_BACKEND", "x11").env("CLBB_NATIVE_LOCK_HELD","1").env("CLBB_SUPERVISED_RESTART", "1");
    if env::var_os("DISPLAY").is_none() { return Err(io::Error::other("X11 or XWayland DISPLAY is required")); }
    for (name, _) in env::vars_os() {
        let text = name.to_string_lossy();
        if text.starts_with("CLBB_ETA_") || text.starts_with("CLBB_ARM64_")
            || text.starts_with("CLBB_TCG_") || text.starts_with("CLBB_TB_")
            || text.starts_with("CLBB_BOOT_") || text.starts_with("CLBB_STARTUP_")
            || text.starts_with("NB_QEMU_DIAG_") || text.starts_with("NB_QEMU_TRACE_")
            || text == "ATL_INPUT_TRACE" || text == "ATL_BOOT_TRACE"
            || text == "ATL_WEBVIEW_NETWORK_TRACE" || text == "WEBKIT_INSPECTOR_HTTP_SERVER"
            || text == "LD_LIBRARY_PATH" || text == "LD_PRELOAD" {
            command.env_remove(name);
        }
    }
    command.stdout(output.try_clone()?).stderr(output);
    // Diagnostic access is per owned runtime, without changing system policy.
    unsafe { command.pre_exec(|| {
        if prctl(0x59616d61, usize::MAX, 0, 0, 0) != 0 { return Err(io::Error::last_os_error()); }
        Ok(())
    }); }
    let lifetime=std::time::Instant::now();
    let mut child = command.spawn()?;
    let pid = child.id();
    let context = launch_scope::new_context(&root, &run, pid, start_ns);
    let metadata = serde_json::to_vec(&context.record)?;
    *failure_scope = Some(context);
    // Atomic current pointer; individual launch evidence is never overwritten.
    let publish = || -> io::Result<()> {
        fs::write(run.join("launch.json"), &metadata)?;
        let pending = logs.join(format!(".current-atl-pid-{}.json", std::process::id()));
        fs::write(&pending, &metadata)?;
        fs::rename(pending, logs.join("current-atl-pid.json"))
    };
    if let Err(error) = publish() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    println!("{{\"runtime_pid\":{pid},\"backend\":\"qemu\",\"start_monotonic_ns\":{start_ns}}}");
    let status = child.wait()?;
    use std::os::unix::process::ExitStatusExt;
    let restart_requested = status.code() == Some(75);
    fs::write(run.join("exit.json"), serde_json::to_vec(&serde_json::json!({
        "success":status.success() || restart_requested,"restart_requested":restart_requested,
        "code":status.code(),"signal":status.signal(),"core_dumped":status.core_dumped(),
        "pid":pid,"launcher_pid":std::process::id(),"start_monotonic_ns":start_ns,
        "finished_unix_ns":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64,
    }))?)?;
    // Process.killProcess(myPid()) uses this exit status only when supervised.
    // Avoid loading a potentially large runtime log on a requested restart.
    if restart_requested { return Ok(RuntimeExit::Restart); }
    let runtime_log=fs::read_to_string(run.join("runtime.log")).unwrap_or_default();
    if wants_update_window(status.success(), &runtime_log) { return Ok(RuntimeExit::Update); }
    let desktop_close=runtime_log.contains("[CLBB_EXIT] desktop_close");
    if status.success() && (lifetime.elapsed().as_secs()>=3||desktop_close){Ok(RuntimeExit::Closed)}
    else {Err(io::Error::other(format!("CLBB runtime exited: {status}; elapsed={:.2}s",lifetime.elapsed().as_secs_f64())))}
}

fn wants_update_window(success:bool,log:&str)->bool {
    success && log.contains("[CLBB_EXIT] update_requested\n")
}
#[cfg(test)]mod update_handoff_tests {
    #[test]
    fn repeated_requests_are_bounded_but_a_later_login_can_restart() {
        let mut history = std::collections::VecDeque::new();
        for n in 0..5 { assert!(super::allow_restart(&mut history, n)); }
        assert!(!super::allow_restart(&mut history, 5));
        assert!(super::allow_restart(&mut history, 60_000_000_000));
        assert!(!super::allow_restart(&mut history, 60_000_000_000));
    }
    #[test]fn only_successful_explicit_handoff_opens_updater(){
        assert!(super::wants_update_window(true,"runtime ready\n[CLBB_EXIT] update_requested\n"));
        assert!(!super::wants_update_window(false,"[CLBB_EXIT] update_requested\n"));
        assert!(!super::wants_update_window(true,"[CLBB_EXIT] desktop_close\n"));
    }
}

fn update_window(root:&std::path::Path,state:&std::path::Path)->io::Result<()> {
    let status=std::process::Command::new(root.join("bin/clbb-update-ui"))
        .env("CLBB_ROOT",root).env("CLBB_ATL_ROOT",root).env("CLBB_STATE_ROOT",state)
        .env_remove("CLBB_ACCOUNT_CHILD").env_remove("CLBB_ACCOUNTS_SOCKET")
        .env("CLBB_UPDATE_MANAGER",root.join("bin/clbb-manager"))
        .env("CLBB_RELEASE_VERSION",fs::read_to_string(root.join("VERSION"))?.trim())
        .env("CLBB_RELEASE_REVISION",fs::read_to_string(root.join("REVISION")).unwrap_or_default().trim())
        .env_remove("CLBB_NATIVE_LOCK_HELD").env_remove("LD_PRELOAD").env_remove("LD_LIBRARY_PATH").status()?;
    if status.success(){Ok(())}else{Err(io::Error::other("Не удалось открыть окно обновления CLBB"))}
}

fn runtime_root() -> io::Result<PathBuf> {
    if let Some(path)=env::var_os("CLBB_ROOT") {
        let root=PathBuf::from(path).canonicalize()?;
        if root.join("run-mlbb.sh").is_file(){return Ok(root);}
        return Err(io::Error::other("CLBB_ROOT is not a runtime directory"));
    }
    let exe=env::current_exe()?.canonicalize()?;
    exe.ancestors().skip(1).take(6).find(|p|p.join("run-mlbb.sh").is_file()&&p.join("env.sh").is_file())
        .map(PathBuf::from).ok_or_else(||io::Error::other("CLBB runtime directory not found next to launcher"))
}
fn main() {
    let args:Vec<_>=env::args().skip(1).collect();
    #[cfg(target_os = "linux")]
    if args == ["--prepare-runtime"] {
        let result = runtime_root().and_then(|root| {
            let state = env::var_os("CLBB_STATE_ROOT").map(PathBuf::from).unwrap_or_else(|| root.clone());
            prepare::run(&root, &state)
        });
        match result {
            Ok(value) => println!("{value}"),
            Err(error) => { eprintln!("CLBB: {error}"); std::process::exit(1); }
        }
        return;
    }
    if matches!(args.first().map(String::as_str),Some("--diagnose"|"--show-last-error"|"--send-report")) {
        let result=(||->io::Result<()>{
            let root=runtime_root()?;let state=env::var_os("CLBB_STATE_ROOT").map(PathBuf::from).unwrap_or_else(||root.clone());
            let path=if args[0]=="--diagnose" {
                let evidence=launch_scope::resolve(&state,None);
                diagnostics::report(&root,&state,"Проверка запуска по запросу / Manual startup check","manual",&evidence)?
            }else{args.get(1).map(PathBuf::from).unwrap_or_else(||state.join("logs/last-diagnostic.json"))};
            if args[0]=="--send-report" {println!("Report sent: {}",diagnostics::send(&path)?);Ok(())}else{diagnostics::show(&path)}
        })();
        if let Err(e)=result{eprintln!("CLBB diagnostics: {e}");std::process::exit(1);}return;
    }
    if args.first().map(String::as_str)==Some("--build-info") {
        let info=runtime_root().ok().map(|root|serde_json::json!({
            "version":fs::read_to_string(root.join("VERSION")).unwrap_or_default().trim(),
            "source_commit":fs::read_to_string(root.join("REVISION")).unwrap_or_default().trim(),
            "runtime":root}));
        println!("{}",info.unwrap_or(serde_json::Value::Null));return;
    }
    if args.first().map(String::as_str)==Some("--version") {
        match runtime_root().and_then(|r|fs::read_to_string(r.join("VERSION"))) {
            Ok(v) => { let label = release_name::display(v.trim()); if label.starts_with("CLBB ") {println!("{label}")} else {println!("CLBB {label}")} }
            Err(_) => println!("CLBB dev"),
        }
        return;
    }
    if args.first().map(String::as_str)==Some("--update-window") {
        let result=runtime_root().and_then(|root|{let state=env::var_os("CLBB_STATE_ROOT").map(PathBuf::from).unwrap_or_else(||root.clone());update_window(&root,&state)});
        if let Err(e)=result {eprintln!("CLBB: {e}");std::process::exit(1);}return;
    }
    if matches!(args.first().map(String::as_str),Some("--update"|"--check-updates"|"--import-game")) {
        let command=if args[0]=="--check-updates"{"--check"}else{&args[0]};
        let result=runtime_root().and_then(|root|std::process::Command::new(root.join("bin/clbb-manager")).arg(command).args(&args[1..]).status());
        match result {Ok(status)=>std::process::exit(status.code().unwrap_or(1)),Err(e)=>{eprintln!("CLBB: {e}");std::process::exit(1);}}
    }
    #[cfg(target_os = "linux")]
    {
        let managed = args.is_empty() && env::var("CLBB_MANAGED_INSTALL").as_deref() == Ok("1")
            && env::var("CLBB_ACCOUNT_CHILD").as_deref() != Ok("1");
        let coordinator = if args.len() == 2 && args[0] == "--workbench-desktop" {
            Some((PathBuf::from(&args[1]), None))
        } else if managed {
            runtime_root().ok().zip(env::var_os("CLBB_INSTALL_ROOT")).and_then(|(root, install)| {
                let script = root.join("distribution/accounts.py");
                script.is_file().then(|| (script, Some(PathBuf::from(install))))
            })
        } else { None };
        if let Some((script, install)) = coordinator {
            if let Err(e) = account_desktop::activate(&script, install.as_deref()) {
                eprintln!("CLBB profiles: {e}");
                std::process::exit(1);
            }
            return;
        }
    }
    let mut failure_scope=None;
    #[cfg(target_os = "linux")]
    let result = launch(&mut failure_scope);
    #[cfg(not(target_os = "linux"))]
    let result: io::Result<()> = Err(io::Error::new(io::ErrorKind::Unsupported, "This runtime is currently available for Linux"));
    if let Err(error) = result {
        eprintln!("CLBB: {error}");
        if let Ok(root)=runtime_root(){
            let state=env::var_os("CLBB_STATE_ROOT").map(PathBuf::from).unwrap_or_else(||root.clone());
            let evidence=match failure_scope.as_ref(){
                Some(context)=>launch_scope::resolve(&state,Some(context)),
                None=>launch_scope::unavailable("Launcher failed before a child launch context was published"),
            };
            if let Ok(path)=diagnostics::report(&root,&state,&error.to_string(),"launch_failure",&evidence){
                if env::var("CLBB_WRAPPED").as_deref()!=Ok("1"){let _=diagnostics::show(&path);}
            }
        }
        std::process::exit(1);
    }
}
