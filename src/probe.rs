// Query primary device attributes before Crossterm starts consuming events.
// DEC capability 4 advertises Sixel. No reply means ordinary text mode.
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

fn reply(bytes: &[u8]) -> Option<(usize, bool)> {
    let start = bytes.windows(3).position(|s| s == b"\x1b[?")?;
    let params = &bytes[start + 3..];
    let end = params.iter().position(|&c| c == b'c')?;
    let mut fields = params[..end].split(|&c| c == b';');
    fields.next();
    Some((start, fields.any(|s| s == b"4")))
}

pub fn detect() -> io::Result<(bool, Vec<u8>)> {
    let input = io::stdin();
    let mut fds = [PollFd::new(&input, PollFlags::IN)];
    // Leave already queued keys for the normal input handler.
    if poll(&mut fds, Some(&Timespec::default()))? != 0 {
        return Ok((false, vec![]));
    }
    io::stdout().write_all(b"\x1b[c")?;
    io::stdout().flush()?;
    let deadline = Instant::now() + Duration::from_millis(180);
    let mut bytes = Vec::new();
    while bytes.len() < 128 {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let timeout = Timespec::try_from(left).unwrap();
        if poll(&mut fds, Some(&timeout))? == 0 {
            break;
        }
        let mut byte = [0u8];
        if rustix::io::read(&input, &mut byte)? == 0 {
            break;
        }
        bytes.push(byte[0]);
        if let Some((start, sixel)) = reply(&bytes) {
            bytes.truncate(start);
            return Ok((sixel, bytes));
        }
    }
    Ok((false, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_accept_complete_sixel_capability() {
        assert_eq!(reply(b"ab\x1b[?62;4;22;28;52c"), Some((2, true)));
        assert_eq!(reply(b"\x1b[?64;14;42c"), Some((0, false)));
        assert_eq!(reply(b"\x1b[?4c"), Some((0, false)));
        assert_eq!(reply(b"\x1b[?62;4;"), None);
    }
}
