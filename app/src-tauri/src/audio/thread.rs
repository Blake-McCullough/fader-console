//! Runs an audio backend on a thread of its own: every call of the backend happens there (Windows
//! COM objects must stay on the thread that made them). The engine sends it jobs.

use std::sync::mpsc;

use tokio::sync::oneshot;

use super::{AudioBackend, AudioError, Session};

type Reply = Result<Vec<Session>, AudioError>;

enum Job {
    /// Read every session; the answer goes to the engine.
    Read(oneshot::Sender<Reply>),
    /// Read, answered to a caller that waits (outside the engine).
    ReadBlocking(mpsc::Sender<Reply>),
    SetVolume(String, f64),
    SetMute(String, bool),
}

/// The audio thread. It ends when every handle to it is gone.
#[derive(Clone)]
pub struct AudioThread {
    jobs: mpsc::Sender<Job>,
}

impl AudioThread {
    /// Starts the thread; `make` builds the backend on it.
    pub fn start<F>(make: F) -> AudioThread
    where
        F: FnOnce() -> Box<dyn AudioBackend> + Send + 'static,
    {
        let (jobs, rx) = mpsc::channel::<Job>();
        let spawned = std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || {
                let mut backend = make();
                for job in rx {
                    match job {
                        Job::Read(reply) => {
                            let _ = reply.send(backend.sessions());
                        }
                        Job::ReadBlocking(reply) => {
                            let _ = reply.send(backend.sessions());
                        }
                        Job::SetVolume(key, v) => {
                            if let Err(e) = backend.set_volume(&key, v) {
                                log::warn!("set volume failed: {e}");
                            }
                        }
                        Job::SetMute(key, m) => {
                            if let Err(e) = backend.set_mute(&key, m) {
                                log::warn!("mute failed: {e}");
                            }
                        }
                    }
                }
            });
        if let Err(e) = spawned {
            log::error!("can't start the audio thread: {e}");
        }
        AudioThread { jobs }
    }

    /// Reads every session; await the answer.
    pub fn read(&self) -> oneshot::Receiver<Reply> {
        let (tx, rx) = oneshot::channel();
        if let Err(mpsc::SendError(Job::Read(tx))) = self.jobs.send(Job::Read(tx)) {
            let _ = tx.send(Err(AudioError("the audio thread stopped".into())));
        }
        rx
    }
}

/// The controller's view of the audio thread: changes are queued (and run in order with the
/// reads), failures are logged there.
impl AudioBackend for AudioThread {
    fn sessions(&mut self) -> Result<Vec<Session>, AudioError> {
        let (tx, rx) = mpsc::channel();
        self.jobs
            .send(Job::ReadBlocking(tx))
            .map_err(|_| AudioError("the audio thread stopped".into()))?;
        rx.recv()
            .map_err(|_| AudioError("the audio thread stopped".into()))?
    }

    fn set_volume(&mut self, key: &str, volume: f64) -> Result<(), AudioError> {
        self.jobs
            .send(Job::SetVolume(key.to_string(), volume))
            .map_err(|_| AudioError("the audio thread stopped".into()))
    }

    fn set_mute(&mut self, key: &str, muted: bool) -> Result<(), AudioError> {
        self.jobs
            .send(Job::SetMute(key.to_string(), muted))
            .map_err(|_| AudioError("the audio thread stopped".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::FakeAudio;

    #[tokio::test]
    async fn jobs_run_in_order_on_the_thread() {
        let fake = FakeAudio::new([Session::new("a", "A", 0.5, false)]);
        let backend = fake.clone();
        let mut audio = AudioThread::start(move || {
            assert_eq!(std::thread::current().name(), Some("audio"));
            Box::new(backend)
        });
        audio.set_volume("a", 0.25).unwrap();
        audio.set_mute("a", true).unwrap();
        let read = audio.read().await.unwrap().unwrap();
        assert_eq!(read[0].volume, 0.25);
        assert!(read[0].muted);
        audio.set_volume("nope", 1.0).unwrap(); // fails there, only logged
        let again = tokio::task::spawn_blocking(move || audio.sessions())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again.len(), 1);
    }
}
