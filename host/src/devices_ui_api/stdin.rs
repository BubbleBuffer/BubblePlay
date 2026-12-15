//! The fixed stdin lines the tray writes to the host, and the thread that reads them.

use std::io::{self, BufRead, BufReader, Read};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;

use super::DevicesCommand;

/// The one line the tray writes to the host's stdin for "Devices...".
pub const OPEN_DEVICES_LINE: &[u8] = b"open-devices\n";

/// The line the tray writes when the Flutter app shows the Devices section.
pub const SHOW_DEVICES_APP_LINE: &[u8] = b"show-devices-app\n";

/// The line the tray writes for "Report a problem": the app opens its report sheet.
pub const OPEN_FEEDBACK_LINE: &[u8] = b"open-feedback\n";

/// What a fixed stdin line asks the host for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StdinRequest {
    /// `open-devices`: open (or raise) the Win32 Devices window.
    OpenDevices,
    /// `show-devices-app`: tell connected app clients to show Devices.
    ShowDevicesApp,
    /// `open-feedback`: tell connected app clients to open the report sheet.
    OpenFeedback,
}

/// Longer stdin lines are discarded unread, so stdin cannot grow memory.
const MAX_STDIN_LINE: usize = 64;

/// The request a stdin line makes. Only the exact `open-devices`,
/// `show-devices-app` and `open-feedback` lines (their line ending aside) count; everything else
/// is ignored.
pub fn parse_stdin_request(line: &[u8]) -> Option<StdinRequest> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    match line {
        b"open-devices" => Some(StdinRequest::OpenDevices),
        b"show-devices-app" => Some(StdinRequest::ShowDevicesApp),
        b"open-feedback" => Some(StdinRequest::OpenFeedback),
        _ => None,
    }
}

/// The command a stdin line asks for. Only the exact `open-devices` line
/// (its line ending aside) counts; everything else is ignored.
pub fn parse_stdin_line(line: &[u8]) -> Option<DevicesCommand> {
    (parse_stdin_request(line) == Some(StdinRequest::OpenDevices)).then_some(DevicesCommand::Open)
}

/// Reads host stdin lines on a thread and forwards each command. The thread
/// ends at end of input or when the command receiver is gone.
pub fn spawn_stdin_reader<R: Read + Send + 'static>(
    reader: R,
    commands: Sender<DevicesCommand>,
) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("devices-stdin".into())
        .spawn(move || {
            read_lines(reader, |line| match parse_stdin_line(line) {
                Some(command) => commands.send(command).is_ok(),
                None => true,
            })
        })
}

/// Reads host stdin lines on a thread and forwards each [`StdinRequest`].
/// The thread ends at end of input or when the receiver is gone.
pub fn spawn_stdin_request_reader<R: Read + Send + 'static>(
    reader: R,
    requests: Sender<StdinRequest>,
) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("devices-stdin".into())
        .spawn(move || {
            read_lines(reader, |line| match parse_stdin_request(line) {
                Some(request) => requests.send(request).is_ok(),
                None => true,
            })
        })
}

/// Feeds each stdin line of at most [`MAX_STDIN_LINE`] bytes to `line_fn`,
/// which returns false to stop reading.
fn read_lines<R: Read>(reader: R, mut line_fn: impl FnMut(&[u8]) -> bool) {
    let mut reader = BufReader::new(reader);
    let mut line = Vec::with_capacity(MAX_STDIN_LINE + 1);
    loop {
        line.clear();
        // One byte past the limit tells an over-long line from a short one.
        let read = match (&mut reader)
            .take(MAX_STDIN_LINE as u64 + 1)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        let complete = line.last() == Some(&b'\n');
        if !complete && read > MAX_STDIN_LINE {
            if discard_line(&mut reader).is_err() {
                break;
            }
            continue;
        }
        if !line_fn(&line) {
            break;
        }
        if !complete {
            // End of input without a line ending.
            break;
        }
    }
}

fn discard_line<R: BufRead>(reader: &mut R) -> io::Result<()> {
    loop {
        let buffered = reader.fill_buf()?;
        if buffered.is_empty() {
            return Ok(());
        }
        match buffered.iter().position(|&byte| byte == b'\n') {
            Some(index) => {
                reader.consume(index + 1);
                return Ok(());
            }
            None => {
                let len = buffered.len();
                reader.consume(len);
            }
        }
    }
}
