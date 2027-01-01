//! Desktop events are infrequent. Sleep until the first event, then batch
//! for at most one window. UI event handlers never wait on the log mutex.
use crate::diagnostics_log::{RollingLog, WRITE_INTERVAL};
use crate::diagnostics_settings::Settings;
use serde_json::Value;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

enum Message {
    Event(Value),
    Settings {
        record: Option<Value>,
        reply: SyncSender<io::Result<()>>,
    },
    Flush(SyncSender<io::Result<()>>),
}

pub(super) struct Writer(SyncSender<Message>);

impl Writer {
    pub fn start(path: PathBuf, settings: PathBuf) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(128);
        std::thread::Builder::new()
            .name("desktop-diagnostics".into())
            .spawn(move || run(RollingLog::new(path), settings, rx))?;
        Ok(Self(tx))
    }

    pub fn event(&self, record: Value) {
        let _ = self.0.try_send(Message::Event(record));
    }

    // Only user-initiated changes, opening the log location and normal
    // shutdown wait for acknowledgement. An unavailable disk must not hang exit.
    fn request(&self, make: impl FnOnce(SyncSender<io::Result<()>>) -> Message) -> io::Result<()> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.0
            .try_send(make(tx))
            .map_err(|_| io::ErrorKind::WouldBlock)?;
        rx.recv_timeout(Duration::from_millis(350))
            .map_err(|_| io::ErrorKind::TimedOut)?
    }

    pub fn flush(&self) -> io::Result<()> {
        self.request(Message::Flush)
    }

    pub fn change(&self, record: Option<Value>) -> io::Result<()> {
        self.request(|reply| Message::Settings { record, reply })
    }
}

fn run(mut log: RollingLog, settings: PathBuf, rx: Receiver<Message>) {
    let limit = || {
        let current = Settings::read(&settings)?;
        Ok(current.enabled().then(|| current.max_bytes()))
    };
    let mut since: Option<Instant> = None;
    loop {
        let message = match since {
            Some(t) if t.elapsed() >= WRITE_INTERVAL => Err(RecvTimeoutError::Timeout),
            Some(t) => rx.recv_timeout(WRITE_INTERVAL.saturating_sub(t.elapsed())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match message {
            Ok(Message::Event(row)) => {
                since.get_or_insert_with(Instant::now);
                if !log.queue(&row).unwrap_or(false) {
                    continue;
                }
                let _ = log.flush(limit);
            }
            Ok(Message::Settings { record, reply }) => {
                // The user may have changed the limit or disabled logging
                // while we waited for another process to finish rotation.
                let latest = || Ok(Some(Settings::read(&settings)?.max_bytes()));
                let result = if let Some(row) = record {
                    if row["enabled"] == false {
                        log.discard();
                        log.queue(&row).and_then(|_| log.flush(latest))
                    } else {
                        log.queue(&row).and_then(|_| log.flush(limit))
                    }
                } else {
                    log.maintain(latest)
                };
                let _ = reply.send(result);
            }
            Ok(Message::Flush(reply)) => {
                let _ = reply.send(log.flush(limit));
            }
            Err(why) => {
                let _ = log.flush(limit);
                if why == RecvTimeoutError::Disconnected {
                    break;
                }
            }
        }
        since = None;
    }
}
