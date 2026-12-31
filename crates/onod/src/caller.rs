//! Which session a hook belongs to: the one whose tab's root process it descends from.
//!
//! Any process of this user can reach the socket and claim anything, and tools
//! inherit `REX_BLOCK`. A process cannot change its ancestry, so only that counts.
use crate::process::ProcessIdentity;
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    io,
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::PathBuf,
};

/// A shell, a runtime and a tool or two are typical. No agent's chain is this long.
const MAX_ANCESTRY: usize = 64;

/// The process that connected and those above it, as they were then. It can be gone by the
/// time that onod gets to what it said (specs/late-hook.spock). Empty if its pid already
/// named a later process.
#[derive(Debug, Clone, Default)]
pub struct Caller(Vec<Ancestor>);

#[derive(Debug, Clone)]
struct Ancestor {
    process: ProcessIdentity,
    program: Option<PathBuf>,
    has_terminal: Option<bool>,
}

impl Caller {
    pub fn of(process: ProcessIdentity) -> Self {
        let look = |process: ProcessIdentity| Ancestor {
            process,
            program: process.program(),
            has_terminal: process.has_terminal(),
        };
        Self(ancestry(process).map(look).collect())
    }
    pub fn pid(&self) -> Option<u32> {
        self.0.first().map(|own| own.process.pid)
    }
}

/// Ask as soon as it has connected.
///
/// The kernel names the caller by a number, and that is the caller's only while it lives:
/// later another process can have it, and then that is whom this has looked at. So this
/// looks first and then asks whether the caller still holds its end of the connection. If
/// it does, it has lived all the while, unless it gave its end to another process. No clock
/// is asked, since one that was set back would turn away a caller that lives.
pub fn connected(stream: &UnixStream) -> io::Result<Caller> {
    let (uid, pid) = credentials(stream)?;
    // SAFETY: geteuid has no preconditions.
    if uid != unsafe { libc::geteuid() } {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let caller = ProcessIdentity::of(pid).map(Caller::of);
    let is_gone = has_hung_up(stream)?;
    Ok(caller.filter(|_| !is_gone).unwrap_or_default())
}

/// Whether the other end of the connection is closed. Does not wait.
fn has_hung_up(stream: &UnixStream) -> io::Result<bool> {
    let mut end = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: libc::POLLHUP,
        revents: 0,
    };
    loop {
        // SAFETY: one pollfd that is valid for this call, which does not wait.
        if unsafe { libc::poll(&mut end, 1, 0) } >= 0 {
            return Ok(end.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(target_vendor = "apple")]
fn credentials(stream: &UnixStream) -> io::Result<(libc::uid_t, u32)> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: both pointers are valid for this call.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut pid: libc::pid_t = 0;
    let mut length = size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: LOCAL_PEERPID writes one pid_t into a buffer of that size.
    let status = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &mut length,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((uid, u32::try_from(pid).map_err(io::Error::other)?))
}

#[cfg(target_os = "linux")]
fn credentials(stream: &UnixStream) -> io::Result<(libc::uid_t, u32)> {
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: SO_PEERCRED writes one ucred into a buffer of that size.
    let status = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &mut length,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((peer.uid, u32::try_from(peer.pid).map_err(io::Error::other)?))
}

/// The root processes of the tabs onod knows, by session.
pub type Roots = BTreeMap<String, ProcessIdentity>;

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The process has gone, or the kernel did not say which it was.
    Unidentified,
    /// It runs in no tab of a session.
    NoTab,
    /// Another agent, started by the tab's own, sent it.
    Nested,
    /// A Codex sent it that is no tab's own. It may be the daemon that all tabs
    /// opened by hand share. That is a child of whichever Codex started it, so
    /// the tab it descends from says nothing.
    OtherCodex,
}

/// Whether `caller` runs in the tab with this root process, or cannot be told apart from
/// one that does.
pub fn is_inside(caller: &Caller, root: ProcessIdentity) -> bool {
    let Caller(chain) = caller;
    let is_cut_off = chain.len() == MAX_ANCESTRY;
    chain.is_empty() || is_cut_off || chain.iter().any(|a| a.process == root)
}

/// The session of the nearest tab above `caller`, if the tab's own agent sent the hook.
pub fn session_of<'a>(caller: &Caller, roots: &'a Roots) -> Result<&'a str, Refusal> {
    let Caller(chain) = caller;
    if chain.is_empty() {
        return Err(Refusal::Unidentified);
    }
    let mut programs = Vec::new();
    for Ancestor {
        process, program, ..
    } in chain
    {
        programs.push(program.clone());
        if let Some((session, _)) = roots.iter().find(|(_, root)| *root == process) {
            return if is_nested(&programs) {
                Err(refused(&programs, Refusal::Nested))
            } else {
                Ok(session)
            };
        }
    }
    Err(refused(&programs, Refusal::NoTab))
}

/// The session whose tab's root process itself has started `caller`. A hook can come from
/// anywhere below the tab's agent, but whatever stands in between can be another agent or a
/// script. A pid alone is not enough: a later process can have it. A command that has taken
/// the place of the agent's shell (`exec`) passes, and cannot be told from a server.
pub fn started_by<'a>(caller: &Caller, roots: &'a Roots) -> Result<&'a str, Refusal> {
    let Caller(chain) = caller;
    if chain.is_empty() {
        return Err(Refusal::Unidentified);
    }
    let tab_of = |a: &Ancestor| roots.iter().find(|(_, root)| **root == a.process);
    if let Some((session, _)) = chain.get(1).and_then(tab_of) {
        return Ok(session);
    }
    Err(match chain.iter().find_map(tab_of) {
        Some(_) => Refusal::Nested,
        None => Refusal::NoTab,
    })
}

/// The agent that ran the hook, if it looks like a session of Claude Code's daemon. The
/// daemon can run below a tab's agent, but not below another session of a daemon: an agent
/// there has started one of its own.
///
/// This proves nothing about where it belongs. It leaves out most agents that another one
/// started: `claude -p` in a tool, also one whose shell is gone or was replaced.
pub fn hosted_agent(caller: &Caller) -> Option<ProcessIdentity> {
    let above_hook = caller.0.get(1..)?;
    let at = above_hook.iter().position(|a| !is_shell(&a.program))?;
    let from_agent = above_hook.get(at..)?;
    let above = daemon_of(from_agent)?;
    let is_below_another = (0..above.len()).any(|i| daemon_of(&above[i..]).is_some());
    (!is_below_another).then_some(from_agent.first()?.process)
}

/// What is above the daemon of an agent that looks like its session: its host and the daemon
/// run the same program, and only the host gave it a terminal. `chain` begins with the agent.
fn daemon_of(chain: &[Ancestor]) -> Option<&[Ancestor]> {
    let [agent, host, daemon, above @ ..] = chain else {
        return None;
    };
    let [own, host_runs, daemon_runs] = [agent, host, daemon].map(|a| name(&a.program));
    let is_one_program = own.is_some() && own == host_runs && own == daemon_runs;
    let is_hosted = agent.has_terminal? && !host.has_terminal? && !daemon.has_terminal?;
    (is_one_program && is_hosted).then_some(above)
}

/// The process and those above it.
fn ancestry(process: ProcessIdentity) -> impl Iterator<Item = ProcessIdentity> {
    let above = |process: &ProcessIdentity| {
        let parent = process.parent()?;
        (parent.pid > 1 && parent != *process).then_some(parent)
    };
    std::iter::successors(Some(process), above).take(MAX_ANCESTRY)
}

fn refused(programs: &[Option<PathBuf>], refusal: Refusal) -> Refusal {
    match agents(programs).next().and_then(name) {
        Some("codex") => Refusal::OtherCodex,
        _ => refusal,
    }
}

/// Whether the agent that ran the hook runs under another copy of itself, as
/// `claude -p` in an agent's shell does. Another harness is told apart by name.
///
/// `programs` leads from `ono hook` up to the tab's root. The agent is the first
/// one after it that is no shell. None of the four starts itself a second time,
/// so the same program further up is another agent. Its file can be another one,
/// since each version has its own, and so has Codex's daemon.
fn is_nested(programs: &[Option<PathBuf>]) -> bool {
    let mut agents = agents(programs);
    let Some(first) = agents.next().and_then(name) else {
        return false;
    };
    let agent = nesting_name(first);
    agents
        .filter_map(name)
        .any(|outer| nesting_name(outer) == agent)
}

/// A running `agy` can be renamed to `agy.<digits>.old` by its updater.
/// Only nesting needs this equivalence. Shells, Codex's shared daemon and
/// the three programs of a hosted Claude session still use exact names.
fn nesting_name(file: &str) -> &str {
    let stamp = file
        .strip_prefix("agy.")
        .and_then(|s| s.strip_suffix(".old"));
    if stamp.is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())) {
        "agy"
    } else {
        file
    }
}

/// From the program that ran the hook upwards, without the shell in between.
fn agents(programs: &[Option<PathBuf>]) -> impl Iterator<Item = &Option<PathBuf>> {
    let above_hook = programs.get(1..).unwrap_or_default();
    above_hook.iter().skip_while(|p| is_shell(p))
}

fn name(program: &Option<PathBuf>) -> Option<&str> {
    program.as_ref()?.file_name().and_then(OsStr::to_str)
}

fn is_shell(program: &Option<PathBuf>) -> bool {
    matches!(
        name(program),
        Some("sh" | "bash" | "zsh" | "dash" | "fish" | "ksh")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::{Child, Command},
        time::Duration,
    };

    /// `sh`, standing in for a tab's root, starts `sleep`, standing in for a hook.
    struct Pane(Child, ProcessIdentity);
    impl Pane {
        fn start() -> Self {
            let pane = Command::new("/bin/sh")
                .args(["-c", "/bin/sleep 30; :"])
                .spawn()
                .unwrap();
            let tool = first_child(pane.id());
            Self(pane, tool)
        }
        fn root(&self) -> ProcessIdentity {
            ProcessIdentity::of(self.0.id()).unwrap()
        }
    }
    fn first_child(pid: u32) -> ProcessIdentity {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let found = Command::new("pgrep")
                .args(["-P", &pid.to_string()])
                .output()
                .unwrap();
            let child = String::from_utf8_lossy(&found.stdout).trim().parse().ok();
            if let Some(child) = child.and_then(ProcessIdentity::of) {
                return child;
            }
            assert!(std::time::Instant::now() < deadline, "sh started nothing");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    impl Pane {
        fn tool(&self) -> ProcessIdentity {
            self.1
        }
    }

    #[test]
    fn what_runs_in_a_tab_or_cannot_be_told_is_inside_it_and_nothing_else() {
        let (pane, other) = (Pane::start(), Pane::start());
        assert!(is_inside(&Caller::of(pane.tool()), pane.root()));
        assert!(is_inside(&Caller::of(pane.root()), pane.root()));
        assert!(is_inside(&Caller::default(), pane.root()));
        assert!(!is_inside(&Caller::of(other.tool()), pane.root()));
    }

    impl Drop for Pane {
        fn drop(&mut self) {
            let tool = i32::try_from(self.1.pid).unwrap();
            // SAFETY: signals the process this test started and has not lost.
            unsafe { libc::kill(tool, libc::SIGKILL) };
            self.0.wait().unwrap();
        }
    }

    #[test]
    fn a_hook_belongs_to_the_tab_it_descends_from_and_to_no_other() {
        let (mine, other) = (Pane::start(), Pane::start());
        let roots = Roots::from([("mine".into(), mine.root())]);
        let caller = Caller::of(mine.1);
        assert_eq!(session_of(&caller, &roots), Ok("mine"));
        let others = Caller::of(other.1);
        assert_eq!(session_of(&others, &roots), Err(Refusal::NoTab));
        let unknown = Caller::default();
        assert_eq!(session_of(&unknown, &roots), Err(Refusal::Unidentified));
        let reused = ProcessIdentity {
            started: mine.root().started + 1,
            ..mine.root()
        };
        let roots = Roots::from([("mine".into(), reused)]);
        assert_eq!(session_of(&caller, &roots), Err(Refusal::NoTab));
    }

    #[test]
    fn only_what_a_tabs_own_root_process_has_started_reports_for_it() {
        let pane = Pane::start();
        let caller = Caller::of(pane.tool());
        let tab = |root| Roots::from([("mine".into(), root)]);
        assert_eq!(started_by(&caller, &tab(pane.root())), Ok("mine"));
        let own = Caller::of(pane.root());
        assert_eq!(started_by(&own, &tab(pane.root())), Err(Refusal::Nested));
        // This process has started the shell, and that has started the caller.
        let above = ProcessIdentity::of(std::process::id()).unwrap();
        assert_eq!(started_by(&caller, &tab(above)), Err(Refusal::Nested));
        let earlier = ProcessIdentity {
            started: pane.root().started - 1,
            ..pane.root()
        };
        assert_eq!(started_by(&caller, &tab(earlier)), Err(Refusal::NoTab));
        let tab = tab(pane.root());
        let unknown = Caller::default();
        assert_eq!(started_by(&unknown, &tab), Err(Refusal::Unidentified));
    }

    #[test]
    fn a_hook_still_belongs_to_its_tab_once_its_process_is_gone() {
        let pane = Pane::start();
        let root = pane.root();
        let caller = Caller::of(pane.tool());
        drop(pane);
        assert!(!root.is_running());
        let roots = Roots::from([("mine".into(), root)]);
        assert_eq!(session_of(&caller, &roots), Ok("mine"));
    }

    const CALLER: &str = "ONO_TEST_CALLER";

    /// Stands in for a caller, in a process of its own: it connects, says something and
    /// hangs up when it is told to, but lives on. As a test it does nothing.
    #[test]
    fn as_caller() {
        use std::io::Write;
        let Ok(socket) = std::env::var(CALLER) else {
            return;
        };
        let mut stream = UnixStream::connect(socket).unwrap();
        stream.write_all(b"said before it went").unwrap();
        let mut told = String::new();
        std::io::stdin().read_line(&mut told).unwrap();
        drop(stream);
        std::io::stdin().read_line(&mut told).unwrap();
    }

    /// Its number can name a later process by then. Here it does not, and still nobody is
    /// looked at.
    #[test]
    fn a_caller_that_has_hung_up_is_nobody() {
        use std::{
            io::{Read, Write},
            os::unix::net::UnixListener,
            process::Stdio,
        };
        // A socket's path must be short.
        let socket = PathBuf::from(format!("/tmp/ono-caller-{}.sock", std::process::id()));
        let listener = UnixListener::bind(&socket).unwrap();
        let mut caller = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "caller::tests::as_caller"])
            .env(CALLER, &socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        std::fs::remove_file(&socket).unwrap();
        assert_eq!(connected(&stream).unwrap().pid(), Some(caller.id()));
        let mut told = caller.stdin.take().unwrap();
        writeln!(told, "hang up").unwrap();
        // Until it has.
        let mut said = vec![];
        stream.read_to_end(&mut said).unwrap();
        assert!(ProcessIdentity::of(caller.id()).is_some_and(|c| c.is_running()));
        // macOS does not even say who it was.
        let now = connected(&stream).ok().and_then(|caller| caller.pid());
        assert_eq!(now, None);
        drop(told);
        assert!(caller.wait().unwrap().success());
    }

    #[test]
    fn only_a_second_copy_of_the_agent_is_nested() {
        let chain = |programs: &[&str]| {
            let programs: Vec<_> = programs
                .iter()
                .map(|p| (!p.is_empty()).then(|| PathBuf::from(p)))
                .collect();
            is_nested(&programs)
        };
        // An empty name is a process of another user, such as `login`.
        for own in [
            &["/ono", "/bin/sh", "/claude"][..],
            &["/ono", "/claude"],
            &["/ono", "/bin/sh", "/claude", "/bin/zsh", ""],
            &["/ono", "/bin/sh", "/codex", "/node"],
            &["/ono", "/node"],
            &["/ono", "/bin/sh"],
            &["/ono", "/pi", "/node"],
            &["/ono", "/node", "/pi"],
            &["/ono", "/agy", "/claude"],
            &["/ono", "/claude", "/claude.12.old"],
            &["/ono", "/codex", "/codex.12.old"],
            &["/ono", "/pi", "/pi.12.old"],
            &["/ono", "/node", "/node.12.old"],
            &["/ono", "/agy", "/agy.12.old/tool"],
        ] {
            assert!(!chain(own), "{own:?}");
        }
        for nested in [
            &["/ono", "/bin/sh", "/claude", "/bin/zsh", "/claude"][..],
            &[
                "/ono", "/bin/sh", "/codex", "/node", "/bin/sh", "/codex", "/node",
            ],
            &["/ono", "/node", "/bin/bash", "/node"],
            &["/ono", "/node", "/node"],
            &["/ono", "/bin/sh", "/2.0/claude", "/bin/zsh", "/1.0/claude"],
            // Codex's daemon, which the Codex of some tab has started.
            &["/ono", "/bin/sh", "/daemon/codex", "/npm/codex", "/bin/sh"],
            &["/ono", "/bin/sh", "/agy", "/bin/zsh", "/agy.123.old"],
            &["/ono", "/agy.0.old", "/other/agy"],
            &["/ono", "/agy.007.old", "/agy.184467440737095516160.old"],
        ] {
            assert!(chain(nested), "{nested:?}");
        }
        for other in [
            "agy.old",
            "agy..old",
            "agy.+1.old",
            "agy.-1.old",
            "agy.1a.old",
            "agy.１２.old",
            "agy.1.2.old",
            "agy.1",
            "agy.1.old.bak",
            "agy.1.old (deleted)",
            "agy-helper.1.old",
            "xagy.1.old",
            "AGY.1.old",
            "agy.1.OLD",
        ] {
            assert!(!chain(&["ono", "agy", other]), "{other}");
            assert!(!chain(&["ono", other, "agy"]), "{other}");
        }
    }

    #[test]
    fn an_updated_tab_refuses_a_nested_hook_but_the_nearest_tab_still_wins() {
        let chain = ["ono", "sh", "agy", "zsh", "agy.47.old"];
        let caller = Caller(
            (10..)
                .zip(chain)
                .map(|(pid, name)| Ancestor {
                    process: ProcessIdentity { pid, started: 1 },
                    program: Some(name.into()),
                    has_terminal: None,
                })
                .collect(),
        );
        let mut roots = Roots::from([("outer".into(), caller.0[4].process)]);
        assert_eq!(session_of(&caller, &roots), Err(Refusal::Nested));
        roots.insert("inner".into(), caller.0[2].process);
        assert_eq!(session_of(&caller, &roots), Ok("inner"));
    }
}
