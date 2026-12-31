//! Stream requests while the caller drains Git output. Neither direction
//! can assume a message or even one record fits in the OS pipe buffer.
use std::io::{self, BufWriter, PipeReader, Write};
use std::thread;

use anyhow::{Context, Result};

/// The callback owns the reader. Drop its Command and finish the child
/// before returning, so an early exit also unblocks the writer.
pub(super) fn exchange<'a, T>(
    records: impl Iterator<Item = &'a str> + Send,
    separator: u8,
    run: impl FnOnce(PipeReader) -> Result<T>,
) -> Result<T> {
    let (reader, writer) = io::pipe().context("create Git input pipe")?;
    thread::scope(|scope| {
        let sender = thread::Builder::new()
            .spawn_scoped(scope, move || {
                let mut input = BufWriter::new(writer);
                for record in records {
                    input.write_all(record.as_bytes())?;
                    input.write_all(&[separator])?;
                }
                input.flush()
            })
            .context("start Git input writer")?;
        let response = run(reader);
        let sent = sender
            .join()
            .map_err(|_| anyhow::anyhow!("Git input writer panicked"))?;
        // Prefer the operation that closed the reader over a resulting broken pipe.
        let value = response?;
        sent.context("write Git input pipe")?;
        Ok(value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn framed_requests_cross_pipe_buffers_and_end_at_eof() -> Result<()> {
        let record = "Art/été tile.png";
        let data = exchange(std::iter::repeat_n(record, 8192), 0, |mut reader| {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes)?;
            Ok(bytes)
        })?;
        assert_eq!(data, "Art/été tile.png\0".repeat(8192).as_bytes());
        Ok(())
    }

    #[test]
    fn early_close_never_masks_either_side_of_a_failed_exchange() {
        let closed = std::sync::Barrier::new(2);
        for result in [Ok(()), Err(anyhow::anyhow!("consumer failed"))] {
            let failed = result.is_err();
            // Force a write after close, independent of the pipe capacity.
            let records = std::iter::once_with(|| {
                closed.wait();
                "one"
            });
            let error = exchange(records, b'\n', |reader| {
                drop(reader);
                closed.wait();
                result
            })
            .unwrap_err();
            if failed {
                assert_eq!(error.to_string(), "consumer failed");
            } else {
                assert_eq!(error.to_string(), "write Git input pipe");
                assert!(error.downcast_ref::<io::Error>().is_some());
            }
        }
    }
}
