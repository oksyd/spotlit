use std::{
    path::Path,
    sync::{Arc, Condvar, Mutex, OnceLock},
    thread,
    time::Instant,
};

use slint::{ComponentHandle, Weak};

use super::{IMAGE_THREAD_STACK_SIZE, window_accepts_image_work};
use crate::{
    MainWindow, PreviewFrame, WallpaperItem,
    diagnostics::{self, Metric},
    image_cache,
    preview_image::decode_display_image,
};

static LOADER: OnceLock<Option<Arc<Loader>>> = OnceLock::new();

#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    id: String,
    path: String,
    fallback: Option<String>,
}

impl Target {
    fn matches(&self, app: &MainWindow) -> bool {
        app.get_active_wallpaper_id() == self.id
            && app.get_preview_source() == self.path
            && self
                .fallback
                .as_ref()
                .is_none_or(|path| app.get_active_wallpaper().image_path == path.as_str())
    }

    fn decode<T>(&self, mut read: impl FnMut(&str) -> Option<T>) -> Option<(String, T)> {
        std::iter::once(&self.path)
            .chain(&self.fallback)
            .find_map(|path| read(path).map(|image| (path.clone(), image)))
    }
}

pub(crate) fn request_preview(app: &MainWindow) {
    if !window_accepts_image_work(app) {
        return;
    }
    let item = app.get_active_wallpaper();
    let path = app.get_preview_source();
    if item.id.is_empty() || path.is_empty() {
        cancel();
        app.set_preview_frame(PreviewFrame::default());
        return;
    }

    let Some((target, pending)) = prepare_preview(app, &item, path.as_str()) else {
        cancel();
        return;
    };
    if let Some(loader) = LOADER.get_or_init(Loader::start) {
        let mut queue = loader.queue.lock().unwrap();
        if queue.schedule(target, pending) {
            loader.changed.notify_one();
        }
    } else {
        apply_result(app, target, None);
    }
}

fn prepare_preview(
    app: &MainWindow,
    item: &WallpaperItem,
    path: &str,
) -> Option<(Target, Pending)> {
    let frame = app.get_preview_frame();
    if frame.id == item.id && frame.failed_path == path {
        return None;
    }
    let mut interim = (!item.preview_path.is_empty() && item.preview_path.as_str() != path)
        .then(|| item.preview_path.to_string());
    // Resolve the best available pixels before the next paint, including on a HiDPI display.
    for source in [&item.image_path, &item.preview_path] {
        if source.is_empty() {
            continue;
        }
        if !(frame.id == item.id && frame.path == *source && frame.image.size().width > 0) {
            let Some(image) = image_cache::display_preview(&item.id, source) else {
                continue;
            };
            app.set_preview_frame(PreviewFrame {
                id: item.id.clone(),
                path: source.clone(),
                image,
                ..Default::default()
            });
        }
        if *source == item.image_path || source.as_str() == path {
            return None;
        }
        interim = None;
        break;
    }
    let target = Target {
        id: item.id.to_string(),
        path: path.to_owned(),
        // A missing on-disk preview shouldn't block access to the local original.
        fallback: (item.preview_path == path
            && !item.image_path.is_empty()
            && item.image_path != path)
            .then(|| item.image_path.to_string()),
    };
    Some((
        target,
        Pending {
            ui: app.as_weak(),
            interim,
        },
    ))
}

pub(super) fn cancel() {
    if let Some(Some(loader)) = LOADER.get() {
        loader.queue.lock().unwrap().cancel();
    }
}

// One visible photo, one replaceable pending job. A generation also distinguishes
// an old A from a new A when the user quickly browses A -> B -> A.
#[derive(Default)]
struct Queue {
    generation: u64,
    active: Option<Target>,
    pending: Option<Pending>,
}

#[derive(Default)]
struct Pending {
    ui: Weak<MainWindow>,
    interim: Option<String>,
}

impl Queue {
    fn schedule(&mut self, target: Target, pending: Pending) -> bool {
        if self.active.as_ref() == Some(&target) {
            return false;
        }
        self.generation += 1;
        self.active = Some(target);
        self.pending = Some(pending);
        true
    }

    fn cancel(&mut self) {
        self.generation += 1;
        self.active = None;
        self.pending = None;
    }

    fn finish(&mut self, generation: u64) -> bool {
        self.generation == generation && self.active.take().is_some()
    }
}

#[derive(Default)]
struct Loader {
    queue: Mutex<Queue>,
    changed: Condvar,
}

impl Loader {
    fn start() -> Option<Arc<Self>> {
        let loader = Arc::new(Self::default());
        let worker = loader.clone();
        thread::Builder::new()
            .name("spotlit-preview".into())
            .stack_size(IMAGE_THREAD_STACK_SIZE)
            .spawn(move || worker.run())
            .inspect_err(|error| tracing::warn!(%error, "failed to spawn preview loader"))
            .ok()?;
        Some(loader)
    }

    fn load_interim(
        self: &Arc<Self>,
        ui: Weak<MainWindow>,
        target: &Target,
        path: String,
        generation: u64,
    ) {
        let Some(decoded) = decode_display_image(Path::new(&path)) else {
            return;
        };
        let loader = self.clone();
        let target = target.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let current = {
                let queue = loader.queue.lock().unwrap();
                queue.generation == generation && queue.active.is_some()
            };
            if current
                && let Some(app) = ui.upgrade()
                && window_accepts_image_work(&app)
                && target.matches(&app)
                && app.get_active_wallpaper().preview_path == path
            {
                display_image(&app, target.id, path, decoded.into_slint_image());
            }
        });
    }

    fn run(self: Arc<Self>) {
        loop {
            let (Pending { ui, interim }, target, generation) = {
                let queue = self.queue.lock().unwrap();
                let mut queue = self
                    .changed
                    .wait_while(queue, |q| q.pending.is_none())
                    .unwrap();
                (
                    queue.pending.take().unwrap(),
                    queue.active.clone().unwrap(),
                    queue.generation,
                )
            };
            if let Some(path) = interim {
                self.load_interim(ui.clone(), &target, path, generation);
            }
            let start = Instant::now();
            let decoded = target.decode(|path| {
                if self.queue.lock().unwrap().generation != generation {
                    return None;
                }
                decode_display_image(Path::new(path))
            });
            if self.queue.lock().unwrap().generation != generation {
                continue;
            }
            diagnostics::record(Metric::CurrentPreview, start.elapsed());
            let loader = self.clone();
            let posted = slint::invoke_from_event_loop(move || {
                let latest = loader.queue.lock().unwrap().finish(generation);
                if latest
                    && let Some(app) = ui.upgrade()
                    && window_accepts_image_work(&app)
                {
                    apply_result(
                        &app,
                        target,
                        decoded.map(|(path, image)| (path, image.into_slint_image())),
                    );
                }
            });
            if let Err(error) = posted {
                self.queue.lock().unwrap().finish(generation);
                tracing::warn!(%error, "could not deliver wallpaper preview");
            }
        }
    }
}

fn display_image(app: &MainWindow, id: String, path: String, image: slint::Image) {
    image_cache::remember_display_preview(&id, &path, &image);
    app.set_preview_frame(PreviewFrame {
        id: id.into(),
        path: path.into(),
        image,
        ..Default::default()
    });
}

fn apply_result(app: &MainWindow, target: Target, decoded: Option<(String, slint::Image)>) {
    if !target.matches(app) {
        return;
    }
    if let Some((path, image)) = decoded {
        display_image(app, target.id, path, image);
    } else {
        // An original can fail after its smaller preview was already displayed.
        let mut frame = app.get_preview_frame();
        if frame.id != target.id || frame.path != app.get_active_wallpaper().preview_path {
            frame = PreviewFrame {
                id: target.id.into(),
                ..Default::default()
            };
        }
        frame.failed_path = target.path.into();
        app.set_preview_frame(frame);
    }
    diagnostics::apply_to_ui(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: &str) -> Target {
        Target {
            id: id.into(),
            path: format!("{id}.jpg"),
            fallback: None,
        }
    }

    #[test]
    fn list_decode_supplies_the_first_preview_without_a_second_read() {
        use crate::preview_image::{DecodedPreviewImage, DecodedThumbnail};
        use crate::ui_events::{apply_decoded_thumbnails, image_load_request_from_item};
        use slint::SharedPixelBuffer;

        let _runtime = slint_snapshot::SnapshotRuntime::builder().build().unwrap();
        let app = MainWindow::new().unwrap();
        let item = WallpaperItem {
            id: "new".into(),
            image_path: "new.jpg".into(),
            preview_path: "new-small.jpg".into(),
            ..Default::default()
        };
        let decoded = DecodedThumbnail {
            thumbnail: DecodedPreviewImage::Rgb(SharedPixelBuffer::new(176, 99)),
            preview: DecodedPreviewImage::Rgb(SharedPixelBuffer::new(960, 540)),
        };
        let request = image_load_request_from_item(&item, 0);
        apply_decoded_thumbnails(&app, vec![(vec![request], decoded)]);
        assert_eq!(
            image_cache::list_thumbnail("new-small.jpg")
                .unwrap()
                .size()
                .width,
            176
        );
        assert!(prepare_preview(&app, &item, "new-small.jpg").is_none());
        assert_eq!(app.get_preview_frame().image.size().width, 960);

        app.set_preview_frame(PreviewFrame::default());
        let (original, pending) = prepare_preview(&app, &item, "new.jpg").unwrap();
        assert_eq!(original, target("new"));
        assert_eq!(app.get_preview_frame().image.size().width, 960);
        assert!(pending.interim.is_none());
        let image = slint::Image::from_rgb8(SharedPixelBuffer::new(1920, 1080));
        image_cache::remember_display_preview("new", "new.jpg", &image);
        assert!(prepare_preview(&app, &item, "new-small.jpg").is_none());
        assert_eq!(app.get_preview_frame().image.size().width, 1920);
        image_cache::release_decoded_images();
    }

    #[test]
    fn cold_original_requests_only_try_the_matching_preview_first() {
        let _runtime = slint_snapshot::SnapshotRuntime::builder().build().unwrap();
        let app = MainWindow::new().unwrap();
        let item = WallpaperItem {
            id: "cold".into(),
            image_path: "cold.jpg".into(),
            preview_path: "cold-small.jpg".into(),
            ..Default::default()
        };
        let (_, pending) = prepare_preview(&app, &item, "cold.jpg").unwrap();
        assert_eq!(pending.interim.as_deref(), Some("cold-small.jpg"));
        let (small, pending) = prepare_preview(&app, &item, "cold-small.jpg").unwrap();
        assert!(pending.interim.is_none());
        let mut reads = Vec::new();
        let decoded = small.decode(|path| {
            reads.push(path.to_owned());
            (path == "cold.jpg").then_some(1)
        });
        assert_eq!(reads, ["cold-small.jpg", "cold.jpg"]);
        assert_eq!(decoded, Some(("cold.jpg".into(), 1)));
        assert_eq!(
            small.decode(|_| Some(2)),
            Some(("cold-small.jpg".into(), 2))
        );
        let changed = WallpaperItem {
            preview_path: Default::default(),
            ..item
        };
        let (_, pending) = prepare_preview(&app, &changed, "cold.jpg").unwrap();
        assert!(pending.interim.is_none());
    }

    #[test]
    fn only_in_flight_duplicates_are_suppressed() {
        let mut queue = Queue::default();
        assert!(queue.schedule(target("a"), Pending::default()));
        assert!(!queue.schedule(target("a"), Pending::default()));
        assert!(queue.finish(queue.generation));
        assert!(queue.schedule(target("a"), Pending::default()));
    }

    #[test]
    fn old_completion_cannot_clear_a_later_request_for_the_same_image() {
        let mut queue = Queue::default();
        queue.schedule(target("a"), Pending::default());
        let previous = queue.generation;
        queue.schedule(target("b"), Pending::default());
        queue.schedule(target("a"), Pending::default());
        assert!(!queue.finish(previous));
        assert_eq!(queue.active, Some(target("a")));
    }

    #[test]
    fn suspension_cancels_work_and_allows_retry() {
        let mut queue = Queue::default();
        queue.schedule(target("a"), Pending::default());
        let previous = queue.generation;
        queue.cancel();
        assert!(queue.pending.is_none());
        assert!(!queue.finish(previous));
        assert!(queue.schedule(target("a"), Pending::default()));
    }

    #[test]
    fn failed_original_preserves_the_displayed_preview_until_retry() {
        let runtime = slint_snapshot::SnapshotRuntime::builder().build().unwrap();
        let app = MainWindow::new().unwrap();
        app.window().show().unwrap();
        runtime.set_size(app.window(), (1920, 1080), 1.).unwrap();
        let item = WallpaperItem {
            id: "full".into(),
            image_path: "full.jpg".into(),
            preview_path: "small.jpg".into(),
            ..Default::default()
        };
        app.set_current_wallpaper(item.clone());
        app.set_preview_frame(PreviewFrame {
            id: item.id.clone(),
            path: item.preview_path.clone(),
            image: slint::Image::from_rgb8(slint::SharedPixelBuffer::new(960, 540)),
            ..Default::default()
        });
        runtime.render(app.window()).unwrap();
        assert_eq!(app.get_preview_source(), "full.jpg");
        apply_result(&app, target("full"), None);
        let frame = app.get_preview_frame();
        assert_eq!(frame.image.size().width, 960);
        assert_eq!(frame.path, "small.jpg");
        assert_eq!(frame.failed_path, "full.jpg");
        assert!(prepare_preview(&app, &item, "full.jpg").is_none());
        app.set_preview_frame(PreviewFrame {
            failed_path: Default::default(),
            ..frame
        });
        let (target, pending) = prepare_preview(&app, &item, "full.jpg").unwrap();
        assert!(pending.interim.is_none());
        assert_eq!(app.get_preview_frame().image.size().width, 960);
        apply_result(
            &app,
            target,
            Some((
                "full.jpg".into(),
                slint::Image::from_rgb8(slint::SharedPixelBuffer::new(1920, 1080)),
            )),
        );
        assert!(app.get_preview_frame().failed_path.is_empty());
        assert_eq!(app.get_preview_frame().image.size().width, 1920);
    }

    #[test]
    fn stale_failures_cannot_replace_a_different_selection_or_resolution() {
        let _runtime = slint_snapshot::SnapshotRuntime::builder().build().unwrap();
        let app = MainWindow::new().unwrap();
        app.set_current_wallpaper(crate::WallpaperItem {
            id: "b".into(),
            image_path: "b.jpg".into(),
            ..Default::default()
        });
        apply_result(&app, target("a"), None);
        apply_result(
            &app,
            Target {
                id: "b".into(),
                path: "thumb.jpg".into(),
                fallback: None,
            },
            None,
        );
        assert!(app.get_preview_frame().failed_path.is_empty());
        apply_result(&app, target("b"), None);
        assert_eq!(app.get_preview_frame().failed_path, "b.jpg");
        apply_result(
            &app,
            target("b"),
            Some((
                "b.jpg".into(),
                slint::Image::from_rgb8(slint::SharedPixelBuffer::new(1, 1)),
            )),
        );
        assert!(app.get_preview_frame().failed_path.is_empty());
        assert_eq!(app.get_preview_frame().image.size().width, 1);
    }
}
