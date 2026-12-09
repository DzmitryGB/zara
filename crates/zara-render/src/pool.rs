//! Worker pool: renders tiles on background threads so the caller (the UI
//! thread) only ever submits jobs and polls results.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::{Cancelled, Renderer, Scene, TileBuf, TileRequest, Token};

struct Job {
    scene: Arc<Scene>,
    req: TileRequest,
    token: Token,
}

/// Outcome of one tile job.
pub struct TileResult {
    pub req: TileRequest,
    pub token: Token,
    /// `Err(Cancelled)` if the job's generation went stale.
    pub tile: Result<TileBuf, Cancelled>,
}

pub struct TilePool {
    jobs: Option<Sender<Job>>,
    results: Receiver<TileResult>,
    workers: Vec<JoinHandle<()>>,
}

impl TilePool {
    /// Start `threads` workers, each with its own renderer from `make`.
    pub fn new<F>(threads: usize, make: F) -> Self
    where
        F: Fn() -> Box<dyn Renderer> + Send + Sync + 'static,
    {
        let (job_tx, job_rx) = channel::<Job>();
        let (res_tx, res_rx) = channel::<TileResult>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let make = Arc::new(make);
        let workers = (0..threads.max(1))
            .map(|_| {
                let (job_rx, res_tx, make) = (job_rx.clone(), res_tx.clone(), make.clone());
                std::thread::spawn(move || {
                    let mut renderer = make();
                    loop {
                        // Hold the lock only while waiting for a job.
                        let job = match job_rx.lock().unwrap().recv() {
                            Ok(j) => j,
                            Err(_) => break, // pool dropped
                        };
                        let tile = if job.token.is_cancelled() {
                            Err(Cancelled)
                        } else {
                            let mut buf = TileBuf::new();
                            renderer
                                .render_tile(&job.scene, &job.req, &job.token, &mut buf)
                                .map(|_| buf)
                        };
                        if res_tx
                            .send(TileResult {
                                req: job.req,
                                token: job.token,
                                tile,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
            })
            .collect();
        Self {
            jobs: Some(job_tx),
            results: res_rx,
            workers,
        }
    }

    /// Queue a tile; returns immediately.
    pub fn submit(&self, scene: Arc<Scene>, req: TileRequest, token: Token) {
        let _ = self.jobs.as_ref().unwrap().send(Job { scene, req, token });
    }

    /// Next finished tile, if any; never blocks.
    pub fn try_recv(&self) -> Option<TileResult> {
        self.results.try_recv().ok()
    }

    /// Block for the next finished tile (for benchmarks and tests).
    pub fn recv(&self) -> Option<TileResult> {
        self.results.recv().ok()
    }
}

impl Drop for TilePool {
    fn drop(&mut self) {
        self.jobs.take(); // closes the queue; workers exit
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}
