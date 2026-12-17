use std::{
    io::{self, BufRead, BufReader, Read},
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
    let (status, output) = capture_output(command, timeout, None, None)?;
    Ok((status.expect("capture waits for exit"), output))
}

pub(super) fn capture_cancellable(
    command: &mut Command,
    timeout: Duration,
    cancelled: &std::sync::atomic::AtomicBool,
) -> io::Result<ExitStatus> {
    if cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let (status, _) = capture_output(command, timeout, None, Some(cancelled))?;
    Ok(status.expect("capture waits for exit"))
}

#[cfg(test)]
pub(super) fn capture_until(
    command: &mut Command,
    timeout: Duration,
    matches: fn(&[u8]) -> bool,
) -> io::Result<Vec<u8>> {
    capture_output(command, timeout, Some(matches), None).map(|(_, output)| output)
}

fn capture_output(
    command: &mut Command,
    timeout: Duration,
    matches: Option<fn(&[u8]) -> bool>,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> io::Result<(Option<ExitStatus>, Vec<u8>)> {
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
            let result = (|| {
                let mut output = Vec::new();
                let mut input = BufReader::new(stdout.take(MAX_OUTPUT + 1));
                if let Some(matches) = matches {
                    loop {
                        let start = output.len();
                        if input.read_until(b'\n', &mut output)? == 0 {
                            break;
                        }
                        if matches(&output[start..]) && output.len() as u64 <= MAX_OUTPUT {
                            return Ok((true, output));
                        }
                    }
                } else {
                    input.read_to_end(&mut output)?;
                }
                if output.len() as u64 > MAX_OUTPUT {
                    return Err(crate::i18n::io_message(io::ErrorKind::InvalidData, "cliOutputTooLarge"));
                }
                Ok((false, output))
            })();
            let _ = send.send(result);
        });
    let time_limit = || crate::i18n::io_message(io::ErrorKind::TimedOut, "cliTimedOut");
    let result = (|| {
        reader?;
        let deadline = Instant::now() + timeout;
        let mut output = None;
        loop {
            if cancelled.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire)) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if output.is_none()
                && let Ok(message) = receive.try_recv()
            {
                let (matched, bytes) = message?;
                if matched {
                    return Ok((None, bytes));
                }
                output = Some(bytes);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if let Some(status) = child.try_wait()? {
                let bytes = match output {
                    Some(bytes) => bytes,
                    None => {
                        receive
                            .recv_timeout(remaining)
                            .map_err(|_| time_limit())??
                            .1
                    }
                };
                return Ok((Some(status), bytes));
            }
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

#[cfg(test)]
#[test]
fn cancellable_cli_stops_a_pending_command() -> io::Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering};

    #[cfg(windows)]
    let (shell, flag, slow) = ("cmd.exe", "/C", "ping -n 5 127.0.0.1");
    #[cfg(not(windows))]
    let (shell, flag, slow) = ("/bin/sh", "-c", "sleep 5");
    let cancelled = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(100));
            cancelled.store(true, Ordering::Release);
        });
        let start = Instant::now();
        let result = capture_cancellable(
            Command::new(shell).args([flag, slow]), Duration::from_secs(10), &cancelled,
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert!(start.elapsed() < Duration::from_secs(4));
    });
    Ok(())
}

#[cfg(test)]
#[test]
fn cli_capture_until_stops_after_observing_the_requested_record() -> io::Result<()> {
    #[cfg(windows)]
    let (shell, flag, task) = ("cmd.exe", "/C", "echo ready & ping -n 10 127.0.0.1 >nul");
    #[cfg(not(windows))]
    let (shell, flag, task) = ("/bin/sh", "-c", "echo ready; sleep 10");
    let output = capture_until(
        Command::new(shell).args([flag, task]),
        Duration::from_secs(3),
        |line| line.starts_with(b"ready"),
    )?;
    assert!(output.starts_with(b"ready"));
    Ok(())
}
