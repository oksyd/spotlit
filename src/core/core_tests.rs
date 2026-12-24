use std::{
    collections::BTreeSet,
    fs,
    ops::Deref,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use image::{Rgb, RgbImage};
use jiff::Timestamp;

use crate::core::{
    AppPaths, ChangeMode, Provider, SpotlightMetadata, SpotlitCore, WallpaperId, WallpaperLibrary,
    normalized_history_limit,
};

#[test]
fn favoriting_copies_and_unfavoriting_removes_wallpaper_file()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("favorite-copy");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 0)?;
    assert!(fs::metadata(&source_image)?.len() > 80_000);

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, vec![source_dir])?;
    core.scan_spotlight_wallpapers()?;

    let wallpaper = core.current_wallpaper().expect("wallpaper was scanned");
    core.set_favorite(&wallpaper.id, true)?;

    let favorite = core
        .list_favorites()
        .into_iter()
        .next()
        .expect("favorite was saved");
    let favorite_path = favorite.favorite_path.expect("favorite path was recorded");
    assert!(favorite_path.exists());

    core.set_favorite(&wallpaper.id, false)?;
    assert!(!favorite_path.exists());
    assert!(core.list_favorites().is_empty());

    Ok(())
}

#[test]
fn sync_enforces_history_limit() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("history-limit-sync");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let first_image = source_dir.join("first.png");
    let second_image = source_dir.join("second.png");
    let third_image = source_dir.join("third.png");
    write_test_wallpaper(&first_image, 1)?;
    write_test_wallpaper(&second_image, 2)?;
    write_test_wallpaper(&third_image, 3)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let first = core
        .import_wallpaper_file(&first_image)?
        .expect("first wallpaper was imported");
    let second = core
        .import_wallpaper_file(&second_image)?
        .expect("second wallpaper was imported");
    let third = core
        .import_wallpaper_file(&third_image)?
        .expect("third wallpaper was imported");

    let mut config = core.config().clone();
    config.max_history_wallpapers = Some(normalized_history_limit(1));
    core.update_config(config)?;

    let candidate = core.wallpaper_for_sync(Some(&third_image))?;
    assert_eq!(candidate.id, third.id);
    core.record_lock_screen_sync(&candidate.id)?;

    let wallpapers = core.list_wallpapers();
    assert_eq!(wallpapers.len(), 2);
    assert!(wallpapers.iter().any(|wallpaper| wallpaper.id == second.id));
    assert!(wallpapers.iter().any(|wallpaper| wallpaper.id == third.id));
    assert!(!first.cached_path.exists());
    assert!(second.cached_path.exists());
    assert!(third.cached_path.exists());

    Ok(())
}

#[test]
fn sync_by_id_records_requested_wallpaper() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("sync-by-id");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let first_image = source_dir.join("first.png");
    let second_image = source_dir.join("second.png");
    write_test_wallpaper(&first_image, 3)?;
    write_test_wallpaper(&second_image, 4)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let first = core
        .import_wallpaper_file(&first_image)?
        .expect("first wallpaper was imported");
    let second = core
        .import_wallpaper_file(&second_image)?
        .expect("second wallpaper was imported");
    let candidate = core.wallpaper_for_sync_by_id(&first.id)?;
    let report = core.record_lock_screen_sync(&candidate.id)?;

    assert_eq!(report.image_path, first.cached_path);
    assert!(
        core.wallpaper(&first.id)
            .expect("first wallpaper remains")
            .last_synced_at
            .is_some()
    );
    assert!(
        core.wallpaper(&second.id)
            .expect("second wallpaper remains")
            .last_synced_at
            .is_none()
    );

    Ok(())
}

#[test]
fn lock_screen_image_preparation_uses_unique_bounded_staging_files()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("lock-screen-staging");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 19)?;

    let paths = AppPaths::new(root.join("data"));
    let lock_screen_dir = paths.lock_screen_dir.clone();
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let wallpaper = core
        .import_wallpaper_file(&source_image)?
        .expect("wallpaper was imported");

    let mut staged_paths = BTreeSet::new();
    for _ in 0..6 {
        staged_paths.insert(core.prepare_lock_screen_image(&wallpaper)?);
    }

    assert_eq!(staged_paths.len(), 6);
    assert!(
        staged_paths
            .iter()
            .all(|path| path != &wallpaper.cached_path)
    );
    assert!(
        staged_paths
            .iter()
            .all(|path| path.parent() == Some(lock_screen_dir.as_path()))
    );
    assert_eq!(fs::read_dir(lock_screen_dir)?.count(), 4);

    Ok(())
}

#[test]
fn rotation_shuffles_eligible_sources_across_restarts_and_keeps_favorites_independent()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("online-rotation");
    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths.clone(), Vec::new())?;
    let mut config = core.config().clone();
    config.change_mode = ChangeMode::RandomLibrary;
    config.sync_providers = BTreeSet::from([Provider::NasaApod]);
    config.rotation_providers = BTreeSet::from([Provider::Commons, Provider::NasaEarth]);
    core.update_config(config)?;
    let mut eligible = BTreeSet::new();
    let mut favorite = None;
    for (index, provider) in [
        Provider::Commons,
        Provider::Commons,
        Provider::NasaEarth,
        Provider::NasaApod,
    ]
    .into_iter()
    .enumerate()
    {
        let path = root.join(format!("source-{index}.png"));
        write_test_wallpaper(&path, index as u32)?;
        let item = core.discover_provider_file(&path, None, provider)?.unwrap();
        if provider == Provider::NasaApod {
            core.set_favorite(&item.id, true)?;
            favorite = Some(item.id);
        } else {
            eligible.insert(item.id);
        }
    }
    let mut previous = None;
    for _ in 0..3 {
        let mut played = BTreeSet::new();
        for _ in 0..eligible.len() {
            core = SpotlitCore::open(paths.clone(), vec![])?;
            let candidate = core
                .wallpaper_rotation_candidate(ChangeMode::RandomLibrary)
                .unwrap();
            assert_ne!(previous.as_ref(), Some(&candidate.id));
            assert!(played.insert(candidate.id.clone()));
            core.record_lock_screen_sync(&candidate.id)?;
            previous = Some(candidate.id);
        }
        assert_eq!(played, eligible);
    }
    let mut config = core.config().clone();
    config.rotation_providers.clear();
    core.update_config(config)?;
    assert!(
        core.wallpaper_rotation_candidate(ChangeMode::RandomLibrary)
            .is_none()
    );
    assert_eq!(
        core.wallpaper_rotation_candidate(ChangeMode::RandomFavorites)
            .map(|w| w.id),
        favorite
    );
    Ok(())
}

#[test]
fn uhd_keeps_the_8k_original_and_reuses_it_after_restart()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("uhd-original");
    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths.clone(), vec![])?;
    let mut config = core.config().clone();
    config.change_mode = ChangeMode::Daily;
    config.daily_provider = Provider::Commons;
    config.sync_providers.insert(Provider::Commons);
    config.image_quality = super::ImageQuality::Uhd;
    core.update_config(config)?;

    let original = root.join("original.jpg");
    image::GrayImage::new(7680, 4320).save(&original)?;
    let metadata = SpotlightMetadata {
        content_id: Some("commons:42".into()),
        title: Some("Original".into()),
        ..Default::default()
    };
    let date = Timestamp::now();
    assert!(core.import_online(&original, Provider::Commons, metadata.clone(), date, false)?);
    drop(core);

    let mut core = SpotlitCore::open(paths, vec![])?;
    assert!(!core.import_online(
        &root.join("never-read"),
        Provider::Commons,
        metadata,
        date,
        true
    )?);
    let selected = core.daily_wallpaper().expect("8K qualifies as UHD");
    assert_eq!((selected.width, selected.height), (7680, 4320));
    assert!(fs::read(selected.cached_path)? == fs::read(original)?);
    assert_eq!(
        image::image_dimensions(selected.thumbnail_path.unwrap())?,
        (960, 540)
    );
    assert_eq!(core.list_wallpapers().len(), 1);
    Ok(())
}

#[test]
fn online_images_keep_their_source_daily_selection_and_dismissals()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("provider-daily");
    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths.clone(), Vec::new())?;
    let mut config = core.config().clone();
    config.change_mode = ChangeMode::Daily;
    config.daily_provider = Provider::Commons;
    config.sync_providers = BTreeSet::from([Provider::Commons, Provider::NasaApod]);
    core.update_config(config)?;
    let path = root.join("source.png");
    let metadata = |key: &str| SpotlightMetadata {
        content_id: Some(key.into()),
        title: Some("Sky".into()),
        ..Default::default()
    };
    let date = Timestamp::now();
    write_test_wallpaper(&path, 1)?;
    assert!(core.import_online(&path, Provider::Commons, metadata("commons:1"), date, false)?);
    assert!(core.daily_wallpaper().is_none());
    assert!(!core.import_online(
        &root.join("never-read"),
        Provider::Commons,
        metadata("commons:1"),
        date,
        true
    )?);
    let selected = core.daily_wallpaper().unwrap();
    assert_eq!(selected.provider, Provider::Commons);
    assert!(selected.cached_path.is_file() && selected.thumbnail_path.unwrap().is_file());
    write_test_wallpaper(&path, 2)?;
    assert!(core.import_online(
        &path,
        Provider::NasaApod,
        metadata("nasa_apod:2"),
        date,
        true
    )?);
    assert_eq!(core.daily_wallpaper().unwrap().id, selected.id);
    let mut config = core.config().clone();
    config.image_quality = super::ImageQuality::Uhd;
    core.update_config(config.clone())?;
    assert!(
        core.daily_wallpaper().is_none(),
        "an HD copy cannot satisfy UHD"
    );
    config.image_quality = super::ImageQuality::Auto;
    config.daily_provider = Provider::NasaApod;
    config.auto_sync_lock_screen = true;
    core.update_config(config.clone())?;
    assert_eq!(core.daily_wallpaper().unwrap().provider, Provider::NasaApod);
    config.set_provider(Provider::NasaApod, super::ProviderSetting::Sync, false);
    core.update_config(config)?;
    assert!(
        core.daily_wallpaper().is_none(),
        "do not fall back to another provider"
    );
    assert_eq!(core.list_wallpapers().len(), 2);
    core.remove_wallpaper(&selected.id)?;
    drop(core);
    let mut reopened = SpotlitCore::open(paths, vec![])?;
    assert!(reopened.dismissed(&metadata("commons:1")));
    assert!(!reopened.import_online(
        &root.join("never-read"),
        Provider::Commons,
        metadata("commons:1"),
        date,
        true
    )?);
    assert_eq!(reopened.list_wallpapers().len(), 1);
    Ok(())
}

#[test]
fn lock_screen_rotation_prefers_unsynced_wallpapers()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("lock-screen-rotation");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let first_image = source_dir.join("first.png");
    let second_image = source_dir.join("second.png");
    write_test_wallpaper(&first_image, 21)?;
    write_test_wallpaper(&second_image, 22)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    core.import_wallpaper_file(&first_image)?
        .expect("first wallpaper was imported");
    core.import_wallpaper_file(&second_image)?
        .expect("second wallpaper was imported");

    let first_candidate = core
        .wallpaper_rotation_candidate(ChangeMode::RandomLibrary)
        .expect("first candidate exists");
    core.record_lock_screen_sync(&first_candidate.id)?;

    let second_candidate = core
        .wallpaper_rotation_candidate(ChangeMode::RandomLibrary)
        .expect("second candidate exists");

    assert_ne!(first_candidate.id, second_candidate.id);
    assert!(
        core.latest_wallpaper_rotation_sync_at(ChangeMode::RandomLibrary)
            .is_some()
    );

    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn lock_screen_information_stays_paired_with_retained_images()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("lock-screen-info");
    fs::create_dir_all(&*root)?;
    let source = root.join("image.png");
    write_test_wallpaper(&source, 19)?;
    let paths = AppPaths::new(root.join("data"));
    let lock_screen_dir = paths.lock_screen_dir.clone();
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let mut wallpaper = core
        .import_wallpaper_file(&source)?
        .expect("imported image");
    let without_info = core.prepare_lock_screen_image(&wallpaper)?;
    assert!(!super::lock_screen_info::info_path(&without_info).exists());
    wallpaper.spotlight = SpotlightMetadata {
        title: Some("Dolomites\nItaly".to_string()),
        caption: Some("Dolomites Italy".to_string()),
        copyright: Some("Photo credit".to_string()),
        ..SpotlightMetadata::default()
    };
    let mut staged = Vec::new();
    for _ in 0..6 {
        let image = core.prepare_lock_screen_image(&wallpaper)?;
        let info: serde_json::Value =
            serde_json::from_slice(&fs::read(super::lock_screen_info::info_path(&image))?)?;
        assert_eq!(info["version"], 1);
        assert_eq!(info["image"], image.file_name().unwrap().to_str().unwrap());
        assert_eq!(info["wallpaper_id"], wallpaper.id.as_str());
        assert_eq!(info["title"], "Dolomites Italy");
        assert_eq!(info["description"], serde_json::Value::Null);
        assert_eq!(info["credit"], "Photo credit");
        staged.push(image);
    }
    assert_eq!(fs::read_dir(&lock_screen_dir)?.count(), 8);
    assert_eq!(staged.iter().filter(|path| path.exists()).count(), 4);
    for image in staged {
        assert_eq!(
            image.exists(),
            super::lock_screen_info::info_path(&image).exists()
        );
    }
    let orphan = lock_screen_dir.join("orphan.png.spotlit.json");
    fs::write(&orphan, "{}")?;
    core.prepare_lock_screen_image(&wallpaper)?;
    assert!(!orphan.exists());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn lock_screen_caption_language_changes_the_sidecar_but_never_the_image_or_credit()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use super::{CaptionLanguage, LanguageMode, lock_screen_info};
    let root = temp_root("caption-language");
    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths.clone(), Vec::new())?;
    let source = root.join("source.png");
    write_test_wallpaper(&source, 21)?;
    let wp = core.import_wallpaper_file(&source)?.unwrap();
    let name = "Emperor Antarctica";
    let scene = "帝企鹅，毛德皇后地，南极洲";
    let credit = "© Stefan Christmann/Nature Picture Library";
    let wp = core.update_wallpaper_spotlight_metadata(
        &wp.id,
        SpotlightMetadata {
            title: Some(name.into()),
            content_id: Some("/th?id=OHR.EmperorAntarctica_ZH-CN2597241765".into()),
            copyright: Some(format!("{scene} （{credit}）")),
            ..Default::default()
        },
    )?;
    let staged = core.prepare_lock_screen_image(&wp)?;
    let original = fs::read(&staged)?;
    let english = "Emperor penguins, Queen Maud Land, Antarctica";
    let empty = Default::default();
    let translations = [("EmperorAntarctica".to_owned(), english.to_owned())].into();
    for (language, expected) in [
        (CaptionLanguage::Original, scene),
        (CaptionLanguage::English, english),
        (CaptionLanguage::German, scene),
        (CaptionLanguage::Original, scene),
    ] {
        let mut config = core.config().clone();
        config.language = LanguageMode::German;
        config.caption_language = language;
        core.update_config(config)?;
        core.refresh_lock_screen_captions(if language == CaptionLanguage::English {
            &translations
        } else {
            &empty
        })?;
        let info: serde_json::Value =
            serde_json::from_slice(&fs::read(lock_screen_info::info_path(&staged))?)?;
        assert_eq!(info["description"], expected);
        assert_eq!(info["credit"], credit);
        assert!(info["title"].is_null());
        assert_eq!(fs::read(&staged)?, original);
        assert_eq!(
            SpotlitCore::open(paths.clone(), Vec::new())?
                .wallpaper(&wp.id)
                .unwrap()
                .display_title(),
            name
        );
        assert!(core.last_applied().is_none());
    }
    Ok(())
}

#[test]
fn lock_screen_favorite_rotation_uses_only_favorites()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("lock-screen-favorite-rotation");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let first_image = source_dir.join("first.png");
    let second_image = source_dir.join("second.png");
    write_test_wallpaper(&first_image, 23)?;
    write_test_wallpaper(&second_image, 24)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let favorite = core
        .import_wallpaper_file(&first_image)?
        .expect("favorite wallpaper was imported");
    let other = core
        .import_wallpaper_file(&second_image)?
        .expect("other wallpaper was imported");
    core.set_favorite(&favorite.id, true)?;

    let candidate = core
        .wallpaper_rotation_candidate(ChangeMode::RandomFavorites)
        .expect("favorite candidate exists");

    assert_eq!(candidate.id, favorite.id);
    assert_ne!(candidate.id, other.id);

    Ok(())
}

#[test]
fn importing_existing_wallpaper_marks_it_as_current_candidate()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("import-existing-current");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let first_image = source_dir.join("first.png");
    let second_image = source_dir.join("second.png");
    write_test_wallpaper(&first_image, 6)?;
    write_test_wallpaper(&second_image, 7)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let first = core
        .import_wallpaper_file(&first_image)?
        .expect("first wallpaper was imported");
    let second = core
        .import_wallpaper_file(&second_image)?
        .expect("second wallpaper was imported");
    assert_eq!(
        core.current_wallpaper()
            .expect("current wallpaper exists")
            .id,
        second.id
    );

    core.import_wallpaper_file(&first_image)?;

    let current = core.current_wallpaper().expect("current wallpaper exists");
    assert_eq!(current.id, first.id);
    assert!(current.seen_at() >= second.seen_at());

    Ok(())
}

#[test]
fn maintenance_removes_wallpapers_with_missing_cached_files()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("maintain-missing-cache");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 5)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let wallpaper = core
        .import_wallpaper_file(&source_image)?
        .expect("wallpaper was imported");
    fs::remove_file(&wallpaper.cached_path)?;

    let report = core.maintain_library()?;

    assert_eq!(report.removed_missing_wallpapers, 1);
    assert!(core.list_wallpapers().is_empty());

    Ok(())
}

#[test]
fn maintenance_regenerates_missing_thumbnails()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("maintain-thumbnail");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 12)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let wallpaper = core
        .import_wallpaper_file(&source_image)?
        .expect("wallpaper was imported");
    let original_thumbnail = wallpaper.thumbnail_path.expect("thumbnail exists");
    fs::remove_file(&original_thumbnail)?;

    let report = core.maintain_library()?;
    let maintained = core
        .wallpaper(&wallpaper.id)
        .expect("wallpaper remains after maintenance");
    let regenerated_thumbnail = maintained.thumbnail_path.expect("thumbnail was restored");

    assert_eq!(report.cleared_missing_thumbnails, 1);
    assert_eq!(report.regenerated_thumbnails, 1);
    assert!(regenerated_thumbnail.exists());

    Ok(())
}

#[test]
fn deferred_scan_does_not_generate_thumbnail_files()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("deferred-scan-thumbnail");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 17)?;

    let paths = AppPaths::new(root.join("data"));
    let thumbnail_dir = paths.thumbnail_dir.clone();
    let mut core = SpotlitCore::open(paths, vec![source_dir])?;

    let report = core.scan_spotlight_wallpapers_deferred_thumbnails()?;
    let wallpaper = core.current_wallpaper().expect("wallpaper was scanned");

    assert_eq!(report.inserted, 1);
    assert!(wallpaper.thumbnail_path.is_none());
    assert_eq!(fs::read_dir(thumbnail_dir)?.count(), 0);

    Ok(())
}

#[test]
fn thumbnail_warm_cache_respects_batch_limit() -> std::result::Result<(), Box<dyn std::error::Error>>
{
    let root = temp_root("thumbnail-warm-limit");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    for index in 0..3 {
        write_test_wallpaper(
            &source_dir.join(format!("wallpaper-{index}.png")),
            30 + index,
        )?;
    }

    let paths = AppPaths::new(root.join("data"));
    let thumbnail_dir = paths.thumbnail_dir.clone();
    let mut core = SpotlitCore::open(paths, vec![source_dir])?;

    core.scan_spotlight_wallpapers_deferred_thumbnails()?;
    assert_eq!(
        core.list_wallpapers()
            .iter()
            .filter(|wallpaper| wallpaper.thumbnail_path.is_some())
            .count(),
        0
    );

    let report = core.warm_thumbnail_cache(2)?;
    let warmed = core
        .list_wallpapers()
        .into_iter()
        .filter(|wallpaper| {
            wallpaper
                .thumbnail_path
                .as_ref()
                .is_some_and(|path| path.exists())
        })
        .count();

    assert_eq!(report.regenerated_thumbnails, 2);
    assert_eq!(warmed, 2);
    assert_eq!(fs::read_dir(thumbnail_dir)?.count(), 2);

    Ok(())
}

#[test]
fn thumbnail_warm_cache_zero_limit_is_noop() -> std::result::Result<(), Box<dyn std::error::Error>>
{
    let root = temp_root("thumbnail-warm-zero");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 34)?;

    let paths = AppPaths::new(root.join("data"));
    let thumbnail_dir = paths.thumbnail_dir.clone();
    let mut core = SpotlitCore::open(paths, vec![source_dir])?;

    core.scan_spotlight_wallpapers_deferred_thumbnails()?;
    let report = core.warm_thumbnail_cache(0)?;

    assert_eq!(report.regenerated_thumbnails, 0);
    assert_eq!(fs::read_dir(thumbnail_dir)?.count(), 0);
    assert!(
        core.current_wallpaper()
            .expect("wallpaper was scanned")
            .thumbnail_path
            .is_none()
    );

    Ok(())
}

#[test]
fn lightweight_maintenance_does_not_regenerate_missing_thumbnails()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("lightweight-maintain-thumbnail");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 18)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let wallpaper = core
        .import_wallpaper_file(&source_image)?
        .expect("wallpaper was imported");
    let original_thumbnail = wallpaper.thumbnail_path.expect("thumbnail exists");
    fs::remove_file(&original_thumbnail)?;

    let report = core.maintain_library_lightweight()?;
    let maintained = core
        .wallpaper(&wallpaper.id)
        .expect("wallpaper remains after maintenance");

    assert_eq!(report.cleared_missing_thumbnails, 1);
    assert_eq!(report.regenerated_thumbnails, 0);
    assert!(maintained.thumbnail_path.is_none());
    assert!(!original_thumbnail.exists());

    Ok(())
}

#[test]
fn trim_unretained_cache_keeps_current_and_favorites()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("trim-manual-cache");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let favorite_image = source_dir.join("favorite.png");
    let removable_image = source_dir.join("removable.png");
    let current_image = source_dir.join("current.png");
    write_test_wallpaper(&favorite_image, 8)?;
    write_test_wallpaper(&removable_image, 9)?;
    write_test_wallpaper(&current_image, 10)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let favorite = core
        .import_wallpaper_file(&favorite_image)?
        .expect("favorite wallpaper was imported");
    let removable = core
        .import_wallpaper_file(&removable_image)?
        .expect("removable wallpaper was imported");
    let current = core
        .import_wallpaper_file(&current_image)?
        .expect("current wallpaper was imported");
    core.set_favorite(&favorite.id, true)?;

    let report = core.trim_unretained_cache()?;

    assert_eq!(report.removed_unretained_wallpapers, 1);
    assert!(favorite.cached_path.exists());
    assert!(!removable.cached_path.exists());
    assert!(current.cached_path.exists());
    assert!(core.wallpaper(&favorite.id).is_some());
    assert!(core.wallpaper(&removable.id).is_none());
    assert!(core.wallpaper(&current.id).is_some());

    drop(core);
    let mut core = SpotlitCore::open(AppPaths::new(root.join("data")), vec![source_dir])?;
    assert_eq!(core.scan_spotlight_wallpapers()?.inserted, 0);
    assert!(!removable.cached_path.exists());
    assert!(
        removable
            .thumbnail_path
            .as_ref()
            .is_some_and(|path| !path.exists())
    );
    assert!(core.wallpaper(&removable.id).is_none());
    assert!(
        core.import_wallpaper_file_deferred_thumbnail(&removable_image)?
            .is_some()
    );
    assert!(
        core.discover_wallpaper_file(&removable_image, None)?
            .is_some()
    );

    Ok(())
}

#[test]
fn historical_import_preserves_current_respects_capacity_and_remembers_dismissals()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("history-backfill");
    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths.clone(), vec![])?;
    let mut config = core.config().clone();
    config.history_days = 100;
    config.max_history_wallpapers = std::num::NonZeroU16::new(1);
    core.update_config(config)?;
    let current = root.join("current.png");
    let historical = root.join("older.png");
    write_test_wallpaper(&current, 10)?;
    write_test_wallpaper(&historical, 11)?;
    let current = core.import_wallpaper_file(&current)?.unwrap();
    let meta = |base: &str| SpotlightMetadata {
        content_id: Some(format!("/th?id=OHR.{base}")),
        title: Some("Harbor".into()),
        ..Default::default()
    };
    let date = "2020-01-01T00:00:00Z".parse()?;
    assert!(core.import_bing_history(&historical, meta("Harbor_EN-US123"), date)?);
    assert!(core.known_bing_slugs().contains("Harbor"));
    let mut config = core.config().clone();
    config.image_quality = super::ImageQuality::Uhd;
    core.update_config(config)?;
    assert!(!core.known_bing_slugs().contains("Harbor"));
    assert_eq!(core.current_wallpaper().unwrap().id, current.id);
    assert!(core.daily_wallpaper().is_none());
    assert!(core.last_applied().is_none());
    assert_eq!(core.history_slots(), 0);
    assert!(!core.import_bing_history(&root.join("never-read"), meta("Other_EN-US456"), date)?);
    let historical_item = core
        .list_wallpapers()
        .into_iter()
        .find(|w| w.id != current.id)
        .unwrap();
    assert_eq!(historical_item.discovered_at, date);
    let thumbnail = historical_item
        .thumbnail_path
        .as_ref()
        .expect("history import creates a thumbnail");
    assert!(image::open(thumbnail)?.width() > 0);
    assert_eq!(historical_item.cached_path, historical_item.source_path);
    assert!(historical_item.cached_path.is_file());
    assert_eq!(
        core.trim_unretained_cache()?.removed_unretained_wallpapers,
        1
    );
    drop(core);
    let mut core = SpotlitCore::open(paths, vec![])?;
    assert_eq!(core.config().history_days, 100);
    assert_eq!(core.history_slots(), 1);
    assert!(core.known_bing_slugs().contains("Harbor"));
    assert!(!core.import_bing_history(&root.join("never-read"), meta("Harbor_EN-US999"), date)?);
    assert!(
        core.discover_wallpaper_file(&historical, Some(&meta("Harbor_ZH-CN111")))?
            .is_none()
    );
    assert!(!core.import_bing_history(&current.cached_path, meta("Other_EN-US456"), date)?);
    Ok(())
}

#[test]
fn removing_wallpaper_deletes_cached_thumbnail_and_favorite_files()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("remove-wallpaper");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 11)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let wallpaper = core
        .import_wallpaper_file(&source_image)?
        .expect("wallpaper was imported");
    core.set_favorite(&wallpaper.id, true)?;

    let favorite = core
        .wallpaper(&wallpaper.id)
        .expect("favorited wallpaper remains");
    let cached_path = favorite.cached_path.clone();
    let thumbnail_path = favorite.thumbnail_path.clone().expect("thumbnail exists");
    let favorite_path = favorite
        .favorite_path
        .clone()
        .expect("favorite copy exists");

    core.remove_wallpaper(&wallpaper.id)?;

    assert!(core.wallpaper(&wallpaper.id).is_none());
    assert!(!cached_path.exists());
    assert!(!thumbnail_path.exists());
    assert!(!favorite_path.exists());
    assert!(source_image.exists());

    Ok(())
}

#[test]
fn exporting_wallpaper_copies_cached_image_to_target()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("export-wallpaper");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 13)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let wallpaper = core
        .import_wallpaper_file(&source_image)?
        .expect("wallpaper was imported");
    let export_path = root.join("exports").join("wallpaper-copy.png");

    let exported_path = core.export_wallpaper(&wallpaper.id, &export_path)?;

    assert_eq!(exported_path, export_path);
    assert!(export_path.exists());
    assert_eq!(fs::read(&export_path)?, fs::read(&wallpaper.cached_path)?);

    Ok(())
}

#[test]
fn spotlight_metadata_is_saved_with_wallpaper()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("spotlight-metadata");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 14)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths.clone(), Vec::new())?;
    let wallpaper = core
        .import_wallpaper_file(&source_image)?
        .expect("wallpaper was imported");
    core.update_wallpaper_spotlight_metadata(
        &wallpaper.id,
        SpotlightMetadata {
            spotlight_id: Some("DS_ArchwaySpitzkoppe".to_string()),
            title: Some("Spitzkoppe, Namibia".to_string()),
            caption: Some("'Eye of Spitzkoppe,' Namibia".to_string()),
            copyright: Some(
                "\u{00a9} Simon Phelps Photography / Moment / Getty Images".to_string(),
            ),
            info_url: Some(
                "https://www.bing.com/spotlight?spotlightid=DS_ArchwaySpitzkoppe&q=Spitzkoppe%2C+Namibia&FORM=MC13ER"
                    .to_string(),
            ),
            content_id: Some("128000000004965589".to_string()),
        },
    )?;

    let reopened = SpotlitCore::open(paths, Vec::new())?;
    let saved = reopened
        .wallpaper(&wallpaper.id)
        .expect("wallpaper was reopened");

    assert_eq!(saved.display_title(), "Spitzkoppe, Namibia");
    assert_eq!(
        saved.spotlight.spotlight_id.as_deref(),
        Some("DS_ArchwaySpitzkoppe")
    );
    assert_eq!(
        saved.spotlight.content_id.as_deref(),
        Some("128000000004965589")
    );

    Ok(())
}

#[test]
fn spotlight_metadata_backfill_adds_missing_fields_without_overwriting()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("spotlight-metadata-backfill");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 17)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths.clone(), Vec::new())?;
    let wallpaper = core
        .import_wallpaper_file(&source_image)?
        .expect("wallpaper was imported");
    let original_cached_path = wallpaper.cached_path.clone();

    let backfilled = core
        .backfill_wallpaper_spotlight_metadata(
            &wallpaper.id,
            SpotlightMetadata {
                title: Some("Spitzkoppe, Namibia".to_string()),
                ..SpotlightMetadata::default()
            },
        )?
        .expect("metadata was backfilled");

    assert_eq!(backfilled.display_title(), "Spitzkoppe, Namibia");
    assert!(backfilled.cached_path.exists());
    assert!(!original_cached_path.exists());

    let merged = core
        .backfill_wallpaper_spotlight_metadata(
            &wallpaper.id,
            SpotlightMetadata {
                spotlight_id: Some("DS_ArchwaySpitzkoppe".to_string()),
                title: Some("Replacement title should not win".to_string()),
                content_id: Some("128000000004965589".to_string()),
                ..SpotlightMetadata::default()
            },
        )?
        .expect("missing fields were backfilled");

    assert_eq!(
        merged.spotlight.title.as_deref(),
        Some("Spitzkoppe, Namibia")
    );
    assert_eq!(
        merged.spotlight.spotlight_id.as_deref(),
        Some("DS_ArchwaySpitzkoppe")
    );
    assert_eq!(
        merged.spotlight.content_id.as_deref(),
        Some("128000000004965589")
    );

    let unchanged = core.backfill_wallpaper_spotlight_metadata(
        &wallpaper.id,
        SpotlightMetadata {
            title: Some("Replacement title should still not win".to_string()),
            spotlight_id: Some("DS_ArchwaySpitzkoppe".to_string()),
            ..SpotlightMetadata::default()
        },
    )?;
    assert!(unchanged.is_none());

    let reopened = SpotlitCore::open(paths, Vec::new())?;
    let saved = reopened
        .wallpaper(&wallpaper.id)
        .expect("wallpaper was reopened");
    assert_eq!(
        saved.spotlight.title.as_deref(),
        Some("Spitzkoppe, Namibia")
    );
    assert_eq!(
        saved.spotlight.spotlight_id.as_deref(),
        Some("DS_ArchwaySpitzkoppe")
    );

    Ok(())
}

#[test]
fn spotlight_metadata_renames_cached_thumbnail_and_favorite_files()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("spotlight-readable-files");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 15)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths, Vec::new())?;
    let wallpaper = core
        .import_wallpaper_file(&source_image)?
        .expect("wallpaper was imported");
    let original_cached_path = wallpaper.cached_path.clone();
    let original_thumbnail_path = wallpaper.thumbnail_path.clone().expect("thumbnail exists");
    core.set_favorite(&wallpaper.id, true)?;
    let original_favorite_path = core
        .wallpaper(&wallpaper.id)
        .expect("favorited wallpaper remains")
        .favorite_path
        .expect("favorite path exists");

    let renamed = core.update_wallpaper_spotlight_metadata(
        &wallpaper.id,
        SpotlightMetadata {
            spotlight_id: Some("DS_ArchwaySpitzkoppe".to_string()),
            title: Some("Spitzkoppe, Namibia".to_string()),
            ..SpotlightMetadata::default()
        },
    )?;

    let expected_image_name = format!("spitzkoppe-namibia-{}.png", wallpaper.id);
    let expected_thumbnail_name = format!("spitzkoppe-namibia-{}.jpg", wallpaper.id);

    assert_eq!(
        renamed
            .cached_path
            .file_name()
            .and_then(|value| value.to_str()),
        Some(expected_image_name.as_str())
    );
    assert_eq!(
        renamed
            .thumbnail_path
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|value| value.to_str()),
        Some(expected_thumbnail_name.as_str())
    );
    assert_eq!(
        renamed
            .favorite_path
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|value| value.to_str()),
        Some(expected_image_name.as_str())
    );
    assert!(renamed.cached_path.exists());
    assert!(
        renamed
            .thumbnail_path
            .as_ref()
            .is_some_and(|path| path.exists())
    );
    assert!(
        renamed
            .favorite_path
            .as_ref()
            .is_some_and(|path| path.exists())
    );
    assert!(!original_cached_path.exists());
    assert!(!original_thumbnail_path.exists());
    assert!(!original_favorite_path.exists());

    Ok(())
}

#[test]
fn scan_preserves_metadata_named_cached_path() -> std::result::Result<(), Box<dyn std::error::Error>>
{
    let root = temp_root("spotlight-preserve-readable-files");
    let source_dir = root.join("source");
    fs::create_dir_all(&source_dir)?;

    let source_image = source_dir.join("wallpaper.png");
    write_test_wallpaper(&source_image, 16)?;

    let paths = AppPaths::new(root.join("data"));
    let mut core = SpotlitCore::open(paths.clone(), vec![source_dir])?;
    core.scan_spotlight_wallpapers()?;
    let wallpaper = core.current_wallpaper().expect("wallpaper was scanned");
    let hash_cache_path = wallpaper.cached_path.clone();

    let renamed = core.update_wallpaper_spotlight_metadata(
        &wallpaper.id,
        SpotlightMetadata {
            spotlight_id: Some("DS_ArchwaySpitzkoppe".to_string()),
            title: Some("Spitzkoppe, Namibia".to_string()),
            ..SpotlightMetadata::default()
        },
    )?;
    let readable_cache_path = renamed.cached_path.clone();

    core.scan_spotlight_wallpapers()?;
    let refreshed = core
        .wallpaper(&wallpaper.id)
        .expect("wallpaper remains after refresh");

    assert_eq!(refreshed.cached_path, readable_cache_path);
    assert!(readable_cache_path.exists());
    assert!(!hash_cache_path.exists());

    Ok(())
}

#[test]
fn library_load_normalizes_legacy_last_seen_at()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("library-normalize");
    let paths = AppPaths::new(root.join("data"));
    paths.ensure_dirs()?;

    let cached_path = paths.wallpaper_dir.join("legacy.jpg");
    let source_path = root.join("source").join("legacy.jpg");
    fs::create_dir_all(source_path.parent().expect("source parent"))?;
    fs::write(&cached_path, b"cached image bytes")?;
    fs::write(&source_path, b"source image bytes")?;

    let library_json = serde_json::json!({
        "wallpapers": {
            "legacy-id": {
                "id": "legacy-id",
                "source_path": source_path,
                "cached_path": cached_path,
                "thumbnail_path": null,
                "width": 1920,
                "height": 1080,
                "sha256": "legacy-sha",
                "discovered_at": "2024-01-02T03:04:05Z",
                "favorited_at": null,
                "last_synced_at": null
            }
        }
    });
    fs::write(
        &paths.library_file,
        serde_json::to_vec_pretty(&library_json)?,
    )?;

    let library = WallpaperLibrary::load(paths.library_file.clone())?;
    let wallpaper = library
        .get(&WallpaperId::new("legacy-id"))
        .expect("legacy wallpaper was loaded");

    assert_eq!(wallpaper.last_seen_at, Some(wallpaper.discovered_at));
    assert!(wallpaper.spotlight.is_empty());
    assert!(fs::read_to_string(&paths.library_file)?.contains("last_seen_at"));

    Ok(())
}

#[test]
fn library_preserves_legacy_timestamps_on_load_and_save()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let root = temp_root("library-timestamps");
    let paths = AppPaths::new(root.join("data"));
    paths.ensure_dirs()?;
    let cached_path = paths.wallpaper_dir.join("legacy.jpg");
    let favorite_path = paths.favorite_dir.join("legacy.jpg");
    fs::write(&cached_path, b"cached image bytes")?;
    fs::write(&favorite_path, b"favorite image bytes")?;
    let id = WallpaperId::new("legacy-id");

    for (stored, canonical) in [
        ("2024-01-02T03:04:05Z", "2024-01-02T03:04:05Z"),
        ("2024-01-02T03:04:05.123Z", "2024-01-02T03:04:05.123Z"),
        ("2024-01-02T03:04:05.123456Z", "2024-01-02T03:04:05.123456Z"),
        (
            "2024-01-02T03:04:05.123456789Z",
            "2024-01-02T03:04:05.123456789Z",
        ),
        (
            "2024-01-02T11:04:05.123456789+08:00",
            "2024-01-02T03:04:05.123456789Z",
        ),
        ("2024-01-01T22:04:05-05:00", "2024-01-02T03:04:05Z"),
        (
            "1969-12-31T23:59:59.999999999Z",
            "1969-12-31T23:59:59.999999999Z",
        ),
    ] {
        let expected: Timestamp = canonical.parse()?;
        let library_json = serde_json::json!({
            "wallpapers": {
                "legacy-id": {
                    "id": "legacy-id",
                    "source_path": cached_path,
                    "cached_path": cached_path,
                    "thumbnail_path": null,
                    "favorite_path": favorite_path,
                    "spotlight": { "title": "Original wallpaper title" },
                    "width": 1920,
                    "height": 1080,
                    "sha256": "legacy-sha",
                    "discovered_at": stored,
                    "last_seen_at": stored,
                    "favorited_at": stored,
                    "last_synced_at": stored
                }
            },
            "daily_wallpaper_id": "legacy-id",
            "last_applied": {
                "id": "legacy-id",
                "title": "Original wallpaper title",
                "applied_at": stored
            }
        });
        fs::write(
            &paths.library_file,
            serde_json::to_vec_pretty(&library_json)?,
        )?;

        let library = WallpaperLibrary::load(paths.library_file.clone())?;
        library.save()?;
        let reloaded = WallpaperLibrary::load(paths.library_file.clone())?;
        assert_eq!(reloaded.list().len(), 1, "{stored}");
        let wallpaper = reloaded.get(&id).expect("legacy wallpaper was preserved");
        assert_eq!(wallpaper.discovered_at, expected, "{stored}");
        assert_eq!(wallpaper.last_seen_at, Some(expected), "{stored}");
        assert_eq!(wallpaper.favorited_at, Some(expected), "{stored}");
        assert_eq!(wallpaper.last_synced_at, Some(expected), "{stored}");
        assert_eq!(wallpaper.favorite_path.as_ref(), Some(&favorite_path));
        assert_eq!(wallpaper.cached_path, cached_path);
        assert_eq!(wallpaper.display_title(), "Original wallpaper title");
        assert_eq!(
            reloaded
                .daily_wallpaper(super::Provider::NATIVE)
                .unwrap()
                .id,
            id
        );
        let applied = reloaded.last_applied().expect("last applied was preserved");
        assert_eq!(applied.id, id);
        assert_eq!(applied.title, "Original wallpaper title");
        assert_eq!(applied.applied_at, expected, "{stored}");

        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&paths.library_file)?)?;
        for field in [
            "discovered_at",
            "last_seen_at",
            "favorited_at",
            "last_synced_at",
        ] {
            assert_eq!(
                saved["wallpapers"]["legacy-id"][field], canonical,
                "{stored}"
            );
        }
        assert_eq!(saved["last_applied"]["applied_at"], canonical, "{stored}");
    }

    Ok(())
}

fn write_test_wallpaper(path: &Path, seed: u32) -> image::ImageResult<()> {
    let image = RgbImage::from_fn(1400, 900, |x, y| {
        Rgb([
            ((x * 17 + y * 3 + seed) % 251) as u8,
            ((x * 5 + y * 29 + seed * 7) % 241) as u8,
            ((x * 13 + y * 11 + seed * 13) % 233) as u8,
        ])
    });
    image.save(path)
}

fn temp_root(name: &str) -> TempRoot {
    TempRoot::new(name)
}

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time before epoch")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("spotlit-{name}-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        Self { path }
    }
}

impl Deref for TempRoot {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.path
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
