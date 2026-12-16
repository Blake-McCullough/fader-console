//! The log: to the terminal and to `fader-console.log` beside `config.json`, which starts again
//! at 512 KB keeping one old file (`fader-console.log.1`), like the Python app's.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::time::OffsetTime;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::Layer;

/// The log file starts again when it would grow past this.
pub const MAX_BYTES: u64 = 512_000;
pub const FILE_NAME: &str = "fader-console.log";

/// A file that's renamed to `<name>.1` (replacing the old one) when it would grow past
/// `max_bytes`, and started again.
pub struct RotatingFile {
    path: PathBuf,
    max_bytes: u64,
    file: Option<File>,
    size: u64,
}

impl RotatingFile {
    pub fn open(path: &Path, max_bytes: u64) -> io::Result<RotatingFile> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let size = file.metadata()?.len();
        Ok(RotatingFile {
            path: path.to_path_buf(),
            max_bytes,
            file: Some(file),
            size,
        })
    }

    fn old_path(&self) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(".1");
        PathBuf::from(name)
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file = None; // closed before it's renamed (Windows won't rename an open file)
        let old = self.old_path();
        let _ = fs::remove_file(&old);
        fs::rename(&self.path, &old)?;
        self.file = Some(
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&self.path)?,
        );
        self.size = 0;
        Ok(())
    }
}

impl Write for RotatingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.size > 0 && self.size + buf.len() as u64 >= self.max_bytes {
            // if that fails, keep logging to the full file rather than losing lines
            if self.rotate().is_err() && self.file.is_none() {
                self.file = Some(
                    OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&self.path)?,
                );
            }
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("log file closed"))?;
        let n = file.write(buf)?;
        self.size += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.file {
            Some(f) => f.flush(),
            None => Ok(()),
        }
    }
}

/// Starts logging: INFO (DEBUG with `verbose`) to stderr and to the log file in `dir`. Call it
/// first thing, before other threads start (the local time offset can only be read then).
/// Keep the guard: the file is flushed when it's dropped.
pub fn init(verbose: bool, dir: &Path) -> Option<WorkerGuard> {
    let level = if verbose {
        LevelFilter::DEBUG
    } else {
        LevelFilter::INFO
    };
    let filter = Targets::new()
        .with_default(level)
        .with_target("btleplug", LevelFilter::WARN)
        .with_target("bluez_async", LevelFilter::WARN)
        .with_target("tao", LevelFilter::WARN)
        .with_target("wry", LevelFilter::WARN);
    let offset = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let timer = OffsetTime::new(
        offset,
        time::macros::format_description!("[hour]:[minute]:[second]"),
    );

    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(io::stderr)
        .with_ansi(false)
        .with_timer(timer.clone())
        .with_filter(filter.clone());

    let (file_layer, guard) = match fs::create_dir_all(dir)
        .and_then(|_| RotatingFile::open(&dir.join(FILE_NAME), MAX_BYTES))
    {
        Ok(file) => {
            let (writer, guard) = tracing_appender::non_blocking(file);
            let layer = tracing_subscriber::fmt::layer()
                .with_writer(writer)
                .with_ansi(false)
                .with_timer(timer)
                .with_filter(filter);
            (Some(layer), Some(guard))
        }
        Err(_) => (None, None),
    };

    let _ = tracing_subscriber::registry()
        .with(stderr)
        .with(file_layer)
        .try_init();
    guard
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_again_at_512_kb_keeping_one_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let old = dir.path().join("fader-console.log.1");
        let line = format!("{}\n", "x".repeat(99)); // 100 bytes
        let mut f = RotatingFile::open(&path, MAX_BYTES).unwrap();
        for _ in 0..5119 {
            f.write_all(line.as_bytes()).unwrap();
        }
        f.flush().unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), 511_900);
        assert!(!old.exists());
        f.write_all(line.as_bytes()).unwrap(); // would reach 512,000
        assert_eq!(fs::metadata(&old).unwrap().len(), 511_900);
        assert_eq!(fs::metadata(&path).unwrap().len(), 100);
        for _ in 0..5120 {
            f.write_all(line.as_bytes()).unwrap();
        }
        // still just one old file
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert_eq!(fs::metadata(&old).unwrap().len(), 511_900);
    }

    #[test]
    fn carries_on_from_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        fs::write(&path, vec![b'a'; 511_990]).unwrap();
        let mut f = RotatingFile::open(&path, MAX_BYTES).unwrap();
        f.write_all(b"0123456789").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), 10);
        assert_eq!(
            fs::metadata(dir.path().join("fader-console.log.1"))
                .unwrap()
                .len(),
            511_990
        );
    }
}
