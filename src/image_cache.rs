use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    ops::Range,
};

use slint::Image;

const DISPLAY_PREVIEW_CACHE_LIMIT: usize = 2;
// A screen of previews must not evict the last two full-size photos.
const QUICK_PREVIEW_CACHE_LIMIT: usize = 16;
const THUMBNAIL_PIXEL_BUDGET: usize = 32 * 1024 * 1024;

impl crate::LibraryViewport {
    pub(crate) fn visible_rows(&self, len: usize) -> Range<usize> {
        let first = (self.first.max(0) as usize).min(len);
        first..first.saturating_add(self.count.max(1) as usize).min(len)
    }

    pub(crate) fn thumbnail_rows(&self, len: usize, upwards: bool) -> impl Iterator<Item = usize> {
        let visible = self.visible_rows(len);
        let screen = self.count.max(1) as usize;
        let before = if upwards { screen } else { 0 };
        let after = if upwards { 0 } else { screen };
        let preceding = visible.start.saturating_sub(before)..visible.start;
        let following = visible.end..visible.end.saturating_add(after).min(len);
        visible.chain(preceding.rev()).chain(following)
    }
}

thread_local! {
    static DISPLAY_PREVIEWS: RefCell<ImageCache> =
        RefCell::new(ImageCache::new(DISPLAY_PREVIEW_CACHE_LIMIT));
    static QUICK_PREVIEWS: RefCell<ImageCache> =
        RefCell::new(ImageCache::new(QUICK_PREVIEW_CACHE_LIMIT));
    static LIST_THUMBNAILS: RefCell<ThumbnailCache> =
        RefCell::new(ThumbnailCache::new(THUMBNAIL_PIXEL_BUDGET));
}

pub(crate) fn remember_display_preview(id: &str, preview_path: &str, image: &Image) {
    let size = image.size();
    let cache = if size.width <= crate::core::THUMBNAIL_MAX_WIDTH
        && size.height <= crate::core::THUMBNAIL_MAX_HEIGHT
    {
        &QUICK_PREVIEWS
    } else {
        &DISPLAY_PREVIEWS
    };
    cache.with_borrow_mut(|cache| cache.remember(id, preview_path, image));
}

pub(crate) fn display_preview(id: &str, preview_path: &str) -> Option<Image> {
    DISPLAY_PREVIEWS
        .with_borrow_mut(|cache| cache.get(id, preview_path))
        .or_else(|| QUICK_PREVIEWS.with_borrow_mut(|cache| cache.get(id, preview_path)))
}

pub(crate) fn pin_visible_thumbnails(paths: HashSet<String>) {
    LIST_THUMBNAILS.with_borrow_mut(|cache| cache.visible = paths);
}

pub(crate) fn remember_list_thumbnail(path: &str, image: Image) -> (Image, Vec<String>) {
    LIST_THUMBNAILS.with_borrow_mut(|cache| cache.insert(path, image))
}

pub(crate) fn list_thumbnail(path: &str) -> Option<Image> {
    LIST_THUMBNAILS.with_borrow_mut(|cache| cache.get(path))
}

pub(crate) fn peek_list_thumbnail(path: &str) -> Option<Image> {
    LIST_THUMBNAILS.with_borrow(|cache| cache.images.get(path).map(|entry| entry.image.clone()))
}

pub(crate) fn release_decoded_images() {
    DISPLAY_PREVIEWS.with_borrow_mut(ImageCache::clear);
    QUICK_PREVIEWS.with_borrow_mut(ImageCache::clear);
    LIST_THUMBNAILS.with_borrow_mut(|cache| *cache = ThumbnailCache::new(THUMBNAIL_PIXEL_BUDGET));
}

struct ThumbnailCache {
    budget: usize,
    bytes: usize,
    clock: u64,
    images: HashMap<String, ThumbnailEntry>,
    visible: HashSet<String>,
}

struct ThumbnailEntry {
    image: Image,
    bytes: usize,
    last_used: u64,
}

impl ThumbnailCache {
    fn new(budget: usize) -> Self {
        Self {
            budget,
            bytes: 0,
            clock: 0,
            images: HashMap::new(),
            visible: HashSet::new(),
        }
    }

    fn get(&mut self, path: &str) -> Option<Image> {
        let entry = self.images.get_mut(path)?;
        self.clock += 1;
        entry.last_used = self.clock;
        Some(entry.image.clone())
    }

    fn insert(&mut self, path: &str, image: Image) -> (Image, Vec<String>) {
        if let Some(cached) = self.get(path) {
            return (cached, Vec::new());
        }
        let size = image.size();
        let bytes = (size.width as usize)
            .saturating_mul(size.height as usize)
            .saturating_mul(4);
        if path.is_empty() || bytes == 0 || bytes > self.budget {
            return (image, vec![path.to_owned()]);
        }
        self.clock += 1;
        self.images.insert(
            path.to_owned(),
            ThumbnailEntry {
                image: image.clone(),
                bytes,
                last_used: self.clock,
            },
        );
        self.bytes += bytes;
        let mut evicted = Vec::new();
        while self.bytes > self.budget {
            // Visible rows take precedence over speculative reads and offscreen history.
            let key = self
                .images
                .iter()
                .min_by_key(|(k, e)| (self.visible.contains(k.as_str()), e.last_used))
                .expect("nonempty over-budget cache")
                .0
                .clone();
            self.bytes -= self.images.remove(&key).unwrap().bytes;
            evicted.push(key);
        }
        (image, evicted)
    }
}

struct ImageCache {
    limit: usize,
    images: VecDeque<CachedImage>,
}

impl ImageCache {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            images: VecDeque::new(),
        }
    }

    fn remember(&mut self, id: &str, preview_path: &str, image: &Image) {
        if id.is_empty() || preview_path.is_empty() || !image_has_pixels(image) || self.limit == 0 {
            return;
        }

        self.remove(id, preview_path);
        self.images.push_back(CachedImage {
            id: id.to_string(),
            preview_path: preview_path.to_string(),
            image: image.clone(),
        });

        while self.images.len() > self.limit {
            self.images.pop_front();
        }
    }

    fn get(&mut self, id: &str, preview_path: &str) -> Option<Image> {
        let position = self
            .images
            .iter()
            .position(|image| image.id == id && image.preview_path == preview_path)?;
        let image = self.images.remove(position)?;
        let result = image.image.clone();
        self.images.push_back(image);
        Some(result)
    }

    fn remove(&mut self, id: &str, preview_path: &str) {
        if let Some(position) = self
            .images
            .iter()
            .position(|image| image.id == id && image.preview_path == preview_path)
        {
            self.images.remove(position);
        }
    }

    fn clear(&mut self) {
        self.images.clear();
    }
}

struct CachedImage {
    id: String,
    preview_path: String,
    image: Image,
}

fn image_has_pixels(image: &Image) -> bool {
    let size = image.size();
    size.width > 0 && size.height > 0
}

#[cfg(test)]
mod tests {
    use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

    use super::{ImageCache, release_decoded_images};

    #[test]
    fn cache_returns_images_by_id_and_preview_path() {
        let mut cache = ImageCache::new(2);
        let image = test_image();

        cache.remember("first", "first.jpg", &image);

        assert!(cache.get("first", "first.jpg").is_some());
        assert!(cache.get("first", "other.jpg").is_none());
        assert!(cache.get("other", "first.jpg").is_none());
    }

    #[test]
    fn cache_evicts_least_recently_used_image() {
        let mut cache = ImageCache::new(2);
        let image = test_image();

        cache.remember("first", "first.jpg", &image);
        cache.remember("second", "second.jpg", &image);
        assert!(cache.get("first", "first.jpg").is_some());
        cache.remember("third", "third.jpg", &image);

        assert!(cache.get("first", "first.jpg").is_some());
        assert!(cache.get("second", "second.jpg").is_none());
        assert!(cache.get("third", "third.jpg").is_some());
    }

    #[test]
    fn thumbnail_budget_counts_pixels_once_per_path_and_protects_visible_rows() {
        let mut cache = super::ThumbnailCache::new(16);
        let big = Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(2, 1));
        cache.insert("visible", big.clone());
        cache.visible.insert("visible".into());
        cache.insert("old", test_image());
        cache.insert("recent", test_image());
        cache.get("old");
        cache.insert("old", test_image());
        assert_eq!(cache.bytes, 16);
        let (_, evicted) = cache.insert("next", test_image());
        assert_eq!(evicted, ["recent"]);
        let (_, evicted) = cache.insert("big", big);
        assert_eq!(evicted, ["old", "next"]);
        assert_eq!(cache.bytes, 16);
        assert!(cache.get("visible").is_some());
    }

    #[test]
    fn cache_can_be_cleared() {
        let mut cache = ImageCache::new(2);
        let image = test_image();

        cache.remember("first", "first.jpg", &image);
        cache.clear();

        assert!(cache.get("first", "first.jpg").is_none());
    }

    #[test]
    fn warming_more_than_a_screen_of_previews_does_not_evict_originals() {
        let full = Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(1920, 1080));
        super::remember_display_preview("a", "a.jpg", &full);
        super::remember_display_preview("b", "b.jpg", &full);
        for row in 0..=super::QUICK_PREVIEW_CACHE_LIMIT {
            super::remember_display_preview(&row.to_string(), "small.jpg", &test_image());
        }
        assert!(super::display_preview("0", "small.jpg").is_none());
        assert!(super::display_preview("1", "small.jpg").is_some());
        assert!(super::display_preview("a", "a.jpg").is_some());
        assert!(super::display_preview("b", "b.jpg").is_some());
        release_decoded_images();
        assert!(super::display_preview("a", "a.jpg").is_none());
        assert!(super::display_preview("1", "small.jpg").is_none());
    }

    #[test]
    fn decoded_image_release_clears_thread_local_caches() {
        let image = test_image();

        super::remember_display_preview("display", "display.jpg", &image);
        super::remember_list_thumbnail("thumb.jpg", image);

        release_decoded_images();

        assert!(super::display_preview("display", "display.jpg").is_none());
        assert!(super::list_thumbnail("thumb.jpg").is_none());
    }

    fn test_image() -> Image {
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(1, 1);
        buffer
            .make_mut_bytes()
            .copy_from_slice(&[255, 255, 255, 255]);
        Image::from_rgba8(buffer)
    }
}
