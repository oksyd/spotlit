use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread,
    time::Instant,
};

use super::{
    IMAGE_THREAD_STACK_SIZE, ImageLoadRequest, MainWindow, Weak, apply_decoded_thumbnails,
    window_accepts_image_work,
};
use crate::{
    diagnostics::{self, Metric},
    preview_image::decode_thumbnail_image,
};

const BATCH_SIZE: usize = 6;

#[derive(Default)]
pub(super) struct ListThumbnailLoader {
    shared: Arc<(Mutex<Jobs>, Condvar)>,
}

#[derive(Default)]
struct Jobs {
    ui: Option<Weak<MainWindow>>,
    epoch: u64,
    queue: DecodeQueue,
}

// A path remains in flight through delivery on the UI thread, not just file decoding.
#[derive(Default)]
struct DecodeQueue {
    pending: VecDeque<PathBuf>,
    waiters: HashMap<PathBuf, Vec<ImageLoadRequest>>,
    in_flight: HashMap<PathBuf, Vec<ImageLoadRequest>>,
}

impl DecodeQueue {
    fn prioritize(&mut self, requests: Vec<ImageLoadRequest>) {
        self.pending.clear();
        self.waiters.clear();
        for request in requests {
            if let Some(waiters) = self.in_flight.get_mut(&request.path) {
                if let Some(old) = waiters.iter_mut().find(|r| r.id == request.id) {
                    old.row = request.row;
                } else {
                    waiters.push(request);
                }
            } else {
                let waiters = self.waiters.entry(request.path.clone()).or_default();
                if waiters.is_empty() {
                    self.pending.push_back(request.path.clone());
                }
                waiters.push(request);
            }
        }
    }

    fn take_batch(&mut self) -> Vec<PathBuf> {
        let paths: Vec<_> = self
            .pending
            .drain(..self.pending.len().min(BATCH_SIZE))
            .collect();
        for path in &paths {
            self.in_flight.insert(
                path.clone(),
                self.waiters.remove(path).expect("queued path has waiters"),
            );
        }
        paths
    }
}

impl ListThumbnailLoader {
    pub(super) fn start() -> Self {
        let loader = Self::default();
        let shared = loader.shared.clone();
        if let Err(error) = thread::Builder::new()
            .name("spotlit-list-thumbnail-loader".into())
            .stack_size(IMAGE_THREAD_STACK_SIZE)
            .spawn(move || Self::run(shared))
        {
            tracing::warn!(%error, "failed to spawn thumbnail loader");
        }
        loader
    }

    pub(super) fn queue(&self, ui: Weak<MainWindow>, requests: Vec<ImageLoadRequest>) {
        let (lock, changed) = &*self.shared;
        let mut jobs = lock.lock().unwrap();
        jobs.ui = Some(ui);
        jobs.queue.prioritize(requests);
        changed.notify_one();
    }

    pub(super) fn cancel_pending(&self) {
        let (lock, changed) = &*self.shared;
        let mut jobs = lock.lock().unwrap();
        jobs.epoch += 1;
        jobs.queue = DecodeQueue::default();
        jobs.ui = None;
        changed.notify_one();
    }

    fn run(shared: Arc<(Mutex<Jobs>, Condvar)>) {
        crate::platform::enter_background_thread_mode();
        loop {
            let (lock, changed) = &*shared;
            let (paths, epoch) = {
                let mut jobs = changed
                    .wait_while(lock.lock().unwrap(), |j| {
                        j.queue.pending.is_empty() || !j.queue.in_flight.is_empty()
                    })
                    .unwrap();
                (jobs.queue.take_batch(), jobs.epoch)
            };
            let started = Instant::now();
            let decoded: Vec<_> = paths
                .into_iter()
                .map(|path| {
                    let image = decode_thumbnail_image(&path);
                    (path, image)
                })
                .collect();
            diagnostics::record(Metric::Thumbnails, started.elapsed());
            let shared = shared.clone();
            if slint::invoke_from_event_loop(move || {
                let (lock, changed) = &*shared;
                let (ui, ready) = {
                    let mut jobs = lock.lock().unwrap();
                    if jobs.epoch != epoch {
                        return;
                    }
                    let ready = decoded
                        .into_iter()
                        .filter_map(|(path, image)| {
                            let requests = jobs.queue.in_flight.remove(&path)?;
                            Some((requests, image?))
                        })
                        .collect();
                    changed.notify_one();
                    (jobs.ui.clone(), ready)
                };
                if let Some(app) = ui
                    .and_then(|w| w.upgrade())
                    .filter(window_accepts_image_work)
                {
                    apply_decoded_thumbnails(&app, ready);
                    diagnostics::apply_to_ui(&app);
                }
            })
            .is_err()
            {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_events::tests::thumbnail_request;

    #[test]
    fn a_scroll_reprioritizes_pending_paths_without_redecoding_active_files() {
        let mut q = DecodeQueue::default();
        q.prioritize(
            (0..12)
                .map(|i| thumbnail_request(&i.to_string(), &format!("{i}.jpg"), i))
                .collect(),
        );
        let started = q.take_batch();
        assert_eq!(started.len(), BATCH_SIZE);
        q.prioritize(vec![
            thumbnail_request("new", "visible.jpg", 0),
            thumbnail_request("3", "3.jpg", 1),
            thumbnail_request("other", "3.jpg", 2),
            thumbnail_request("ahead", "7.jpg", 3),
        ]);
        assert_eq!(q.in_flight.len(), BATCH_SIZE);
        assert_eq!(
            q.in_flight[&PathBuf::from("3.jpg")]
                .iter()
                .map(|r| r.row)
                .collect::<Vec<_>>(),
            [Some(1), Some(2)]
        );
        assert_eq!(
            q.pending.into_iter().collect::<Vec<_>>(),
            [PathBuf::from("visible.jpg"), PathBuf::from("7.jpg")]
        );
    }
}
