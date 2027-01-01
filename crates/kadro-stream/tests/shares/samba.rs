//! A Samba of the test's own, where there is one: `smbd` on the usual place, or
//! where `KADRO_SMBD` says. It needs no rights, and touches nothing outside its
//! folder.

use std::{
    env, fs,
    io::Write,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::Duration,
};

use tempfile::TempDir;

pub const SECRET: &str = "open sesame";

pub struct Samba {
    process: Child,
    folder: TempDir,
    pub port: u16,
    /// It can tell its shares, which takes programs that are only found where
    /// they were installed.
    pub tells_shares: bool,
}

impl Samba {
    /// `None` when there is none on this machine.
    pub fn start() -> Option<Self> {
        let usual = PathBuf::from("/usr/sbin/smbd");
        let program = env::var_os("KADRO_SMBD").map_or(usual, PathBuf::from);
        let users = program.parent().unwrap().join("../bin/pdbedit");
        // A Mac has an `smbd` of Apple's in the usual place, which is no Samba and comes without the other.
        if !program.exists() || !users.exists() {
            eprintln!("skipped: there is no Samba on this machine");
            return None;
        }
        let folder = tempfile::tempdir().unwrap();
        let at = folder.path().display();
        for name in ["films", "own", "state", "run"] {
            fs::create_dir(folder.path().join(name)).unwrap();
        }
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let me = user();
        let config = format!(
            "[global]
             smb ports = {port}
             interfaces = lo
             bind interfaces only = yes
             server role = standalone
             map to guest = Bad User
             guest account = {me}
             private dir = {at}/state
             lock directory = {at}/run
             state directory = {at}/state
             cache directory = {at}/state
             pid directory = {at}/run
             ncalrpc dir = {at}/run/ncalrpc
             log file = {at}/log
             disable spoolss = yes
             load printers = no
             [films]
             path = {at}/films
             guest ok = yes
             [own]
             path = {at}/own
             valid users = {me}
             [others]
             path = {at}/own
             valid users = nobody
             [secret$]
             path = {at}/films
             guest ok = yes
             [sealed]
             path = {at}/films
             valid users = {me}
             server smb encrypt = required
             "
        );
        let file = folder.path().join("smb.conf");
        fs::write(&file, config).unwrap();
        let mut adding = Command::new(users)
            .args(["-a", "-t", "-u", &me, "-s"])
            .arg(&file)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let typed = format!("{SECRET}\n{SECRET}\n");
        adding.stdin.take().unwrap().write_all(typed.as_bytes()).unwrap();
        assert!(adding.wait().unwrap().success(), "Samba takes a user");
        // With a socket for its input it would take that for a client.
        let process = Command::new(&program)
            .args(["--foreground", "--no-process-group", "-s"])
            .arg(&file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        for _ in 0..100 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            sleep(Duration::from_millis(50));
        }
        let tells_shares = program == Path::new("/usr/sbin/smbd");
        Some(Samba { process, folder, port, tells_shares })
    }

    /// A place in a folder of its, which the share of that name shows.
    pub fn at(&self, path: &str) -> PathBuf {
        self.folder.path().join(path)
    }

    pub fn write(&self, path: &str, data: &[u8]) {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
}

impl Drop for Samba {
    fn drop(&mut self) {
        // Those it started for its clients notice.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Whose account the test runs on.
pub fn user() -> String {
    let told = Command::new("id").arg("-un").output().unwrap().stdout;
    String::from_utf8(told).unwrap().trim().to_owned()
}
