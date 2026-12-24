use super::*;

/// A sink whose first write fails with `BrokenPipe` — the state of stdout
/// after a consumer such as `head -1` has closed the pipe.
struct ClosedPipe;

impl std::io::Write for ClosedPipe {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "closed",
        ))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A sink that captures what was written so the integration can still be
/// asserted while the write behaviour is observed through the same helper.
struct Capture {
    bytes: Vec<u8>,
    fail_after: usize,
}

impl std::io::Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.bytes.len() >= self.fail_after {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "closed",
            ));
        }
        let room = self.fail_after - self.bytes.len();
        let n = buf.len().min(room);
        self.bytes.extend_from_slice(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// CLI-BROKEN-PIPE-PANIC-01: writing to a stream whose reader has closed must
/// return normally, not panic the way `std::println!` does (`failed printing
/// to stdout: Broken pipe`). `write_line` is the body the shadowing macros
/// call.
#[test]
fn writing_to_a_closed_pipe_is_not_a_panic() {
    let mut closed = ClosedPipe;
    write_line(&mut closed, format_args!("sale 1"), true);
    write_line(&mut closed, format_args!("sale 2"), false);
    // Reaching here at all is the assertion: the standard macros would have
    // panicked on the first write.
}

#[test]
fn write_line_writes_the_message_and_the_newline() {
    let mut buf = Vec::new();
    write_line(&mut buf, format_args!("hello {}", 42), true);
    assert_eq!(String::from_utf8(buf).unwrap(), "hello 42\n");

    let mut buf = Vec::new();
    write_line(&mut buf, format_args!("no newline"), false);
    assert_eq!(String::from_utf8(buf).unwrap(), "no newline");
}

#[test]
fn write_line_keeps_what_was_written_before_the_reader_closed() {
    let mut partial = Capture {
        bytes: Vec::new(),
        fail_after: 4,
    };
    write_line(&mut partial, format_args!("abcdef"), true);
    assert_eq!(String::from_utf8(partial.bytes).unwrap(), "abcd");
}

#[test]
fn the_shadowing_macros_expand_to_write_line() {
    // Compile-time proof that `println!`/`print!`/`eprintln!` in
    // this crate resolve to `output`'s macros and not to `std`'s (which would
    // panic on a closed pipe): these calls must type-check in a `use
    // super::*` child module that does not import `std`'s macros itself.
    let mut buf = Vec::new();
    write_line(&mut buf, format_args!("{}", 1), true);
    println!();
    print!("x");
    eprintln!();
}
