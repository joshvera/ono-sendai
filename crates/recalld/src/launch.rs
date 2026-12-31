//! Only the explicit install and uninstall commands change launchd configuration.
use recalld::Result;
use std::{
    fs,
    io::{ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const LABEL: &str = "dev.ono-sendai.recalld";

fn domain() -> String {
    // SAFETY: geteuid has no arguments and cannot fail.
    format!("gui/{}", unsafe { libc::geteuid() })
}
fn target() -> String {
    format!("{}/{LABEL}", domain())
}

fn command(args: &[&str]) -> Result<bool> {
    if !cfg!(target_os = "macos") {
        return Err("launchd is available on macOS only".into());
    }
    Ok(Command::new("/bin/launchctl")
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?
        .success())
}
pub fn start() -> Result<()> {
    if !command(&["kickstart", &target()])? {
        return Err("launchd could not start recalld. Check recalld install".into());
    }
    Ok(())
}
fn unload() -> Result<()> {
    let target = target();
    if command(&["print", &target])? {
        let _ = command(&["bootout", &target])?;
        let end = Instant::now() + Duration::from_secs(25);
        while command(&["print", &target])? {
            if Instant::now() >= end {
                return Err("timed out stopping the LaunchAgent".into());
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(())
}

fn plist(binary: &str, log: &str) -> String {
    let escaped = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let (binary, log) = (escaped(binary), escaped(log));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array><string>{binary}</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ProcessType</key><string>Background</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#
    )
}

pub fn install(home: &Path) -> Result<()> {
    if !cfg!(target_os = "macos") {
        return Err("LaunchAgents require macOS".into());
    }
    let dir = home.join("Library/LaunchAgents");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{LABEL}.plist"));
    let temp = dir.join(format!(".{LABEL}.{}.tmp", std::process::id()));
    let exe = std::env::current_exe()?;
    // launchd makes the file and not its directory. What recalld says when it
    // refuses to start would be lost.
    let log = recalld::prepare(home)?.join("recalld.log");
    let data = plist(
        exe.to_str().ok_or("binary path is not UTF-8")?,
        log.to_str().ok_or("log path is not UTF-8")?,
    );
    let mut output = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)?;
    let write = || -> Result<()> {
        output.write_all(data.as_bytes())?;
        output.sync_all()?;
        drop(output);
        fs::rename(&temp, &path)?;
        Ok(())
    };
    if let Err(e) = write() {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    unload()?;
    if !command(&[
        "bootstrap",
        &domain(),
        path.to_str().ok_or("LaunchAgent path is not UTF-8")?,
    ])? {
        return Err("launchd could not load the recalld LaunchAgent".into());
    }
    Ok(())
}
pub fn uninstall(home: &Path) -> Result<()> {
    unload()?;
    match fs::remove_file(
        home.join("Library/LaunchAgents")
            .join(format!("{LABEL}.plist")),
    ) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn login_job_runs_only_the_record_writer() {
        let xml = super::plist("/tools/A & B/<sample>", "/home/<x> & y/recalld.log");
        assert!(xml.contains(
            "<key>StandardErrorPath</key><string>/home/&lt;x&gt; &amp; y/recalld.log</string>"
        ));
        assert!(xml.contains("<array><string>/tools/A &amp; B/&lt;sample&gt;</string></array>"));
        assert!(xml.contains("<key>KeepAlive</key><true/>"));
        assert!(xml.contains("<key>RunAtLoad</key><true/>"));
        assert!(xml.contains("<string>dev.ono-sendai.recalld</string>"));

        #[cfg(target_os = "macos")]
        {
            use std::{
                io::Write,
                process::{Command, Stdio},
            };
            let mut lint = Command::new("/usr/bin/plutil")
                .args(["-lint", "--", "-"])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            lint.stdin
                .take()
                .unwrap()
                .write_all(xml.as_bytes())
                .unwrap();
            assert!(lint.wait().unwrap().success());
        }
    }
}
