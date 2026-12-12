use std::{
    io::{self, Read},
    process::{Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const MAX_OUTPUT: u64 = 256 * 1024;

pub(super) fn capture(
    command: &mut Command,
    timeout: Duration,
) -> io::Result<(ExitStatus, Vec<u8>)> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    #[cfg(windows)]
    let job = match crate::platform::attach_kill_on_close_job(&child) {
        Ok(job) => job,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    };
    let stdout = child.stdout.take().expect("CLI stdout is piped");
    let (send, receive) = mpsc::sync_channel(1);
    let reader = thread::Builder::new()
        .name("angelos-cli-output".into())
        .spawn(move || {
            let mut bytes = Vec::new();
            let result = stdout
                .take(MAX_OUTPUT + 1)
                .read_to_end(&mut bytes)
                .and_then(|size| {
                    if size as u64 > MAX_OUTPUT {
                        Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "A saída da CLI é grande demais.",
                        ))
                    } else {
                        Ok(bytes)
                    }
                });
            let _ = send.send(result);
        });
    let time_limit = || io::Error::new(io::ErrorKind::TimedOut, "A CLI não respondeu a tempo.");
    let result = (|| {
        reader?;
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = child.try_wait()? {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let bytes = receive
                    .recv_timeout(remaining)
                    .map_err(|_| time_limit())??;
                return Ok((status, bytes));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(time_limit());
            }
            thread::sleep(remaining.min(Duration::from_millis(20)));
        }
    })();
    #[cfg(windows)]
    drop(job);
    #[cfg(target_os = "linux")]
    if let Some(group) = rustix::process::Pid::from_raw(child.id() as i32) {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[cfg(test)]
#[test]
fn cli_capture_preserves_exit_status_and_bounds_slow_commands() -> io::Result<()> {
    #[cfg(windows)]
    let (shell, flag, status, slow) = ("cmd.exe", "/C", "exit 7", "ping -n 5 127.0.0.1");
    #[cfg(not(windows))]
    let (shell, flag, status, slow) = ("/bin/sh", "-c", "exit 7", "sleep 5");
    let (status, _) = capture(
        Command::new(shell).args([flag, status]),
        Duration::from_secs(5),
    )?;
    assert_eq!(status.code(), Some(7));
    let start = Instant::now();
    let error = capture(
        Command::new(shell).args([flag, slow]),
        Duration::from_millis(150),
    )
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(start.elapsed() < Duration::from_secs(4));
    Ok(())
}
