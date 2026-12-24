use std::error::Error;

use slint::ComponentHandle;
use slint_snapshot::{
    SnapshotRuntime,
    comparison::ComparisonPolicy,
    runtime::ClockMode,
    testing::{SnapshotAssertion, SnapshotMode, SnapshotStore},
};

slint::slint! {
    #[edition = "1.19"]
    import "fixtures/Tuffy.ttf";
    import { SourceStatus, DisplayPolicy, LockScreenState, SettingsPage, UpdateAction, UpdateStatus, WallpaperPolicy } from "../src/ui/models.slint";
    import { MainWindow } from "../src/ui/app-window.slint";

    export component SnapshotHarness inherits MainWindow {
        default-font-family: "Tuffy";
        current-wallpaper: root.wallpapers[0];
        wallpapers: [
            { provider: "bing", id: "bing-us-2026-08-07", title: "Lake Tahoe at Sunrise",
              caption: "Sierra Nevada, California, United States", details: "3840 x 2160 | 2026-08-07 14:30",
              preview-path: "fixture-wallpaper.jpg", list-subtitle: "3840×2160 · 2026-08-07" },
            { provider: "commons", id: "pacific-coast", title: "Pacific Coast", details: "1920 x 1080 | 2026-08-06 10:00", list-subtitle: "1920×1080 · 2026-08-06", favorite: true },
        ];
        favorite-wallpapers: [root.wallpapers[1]];
        library-sources: { codes: ["", "bing", "commons"], labels: ["All sources", "Bing (US)", "Commons"] };
        lock-screen-state: root.snapshot-spotlight ? LockScreenState.native : root.snapshot-lock-state;
        current-is-daily: true;
        provider-options: [
            { code: "bing", sync: true, rotate: true },
            { code: "commons", sync: true, rotate: false, proxy: true, status: SourceStatus.syncing },
            { code: "nasa_earth", sync: false, rotate: true },
            { code: "nasa_apod", sync: false, rotate: false },
            { code: "local", sync: false, rotate: true },
        ];
        change-mode: root.snapshot-policy;
        gnome-integration-update-available: root.snapshot-extension-update;
        last-applied-id: root.snapshot-applied ? root.current-id : "";
        last-applied-time: root.snapshot-applied ? "2026-08-07 14:30" : "";
        lock-screen-display: DisplayPolicy.plugged-in;
        update-status-text: root.snapshot-update-status;
        update-status-kind: root.snapshot-downloading ? UpdateStatus.downloading : UpdateStatus.not-checked;
        update-transfer: { percent: 46, amount: "3.9 MiB / 8.5 MiB", speed: "672.0 KiB/s" };
        update-action-kind: root.snapshot-update-action;
        update-proxy-mode: root.snapshot-proxy-mode;
        update-proxy-url: root.snapshot-settings-page == SettingsPage.sources
            ? "http://127.0.0.1:7890" : root.snapshot-proxy-url;

        history-change: { limit: 100, count: root.snapshot-removals };
        in-out property <int> snapshot-removals: 0;
        in-out property <bool> snapshot-show-settings: false;
        in-out property <SettingsPage> snapshot-settings-page: SettingsPage.wallpaper;
        in-out property <LockScreenState> snapshot-lock-state: LockScreenState.ready;
        in-out property <bool> snapshot-dark-theme: false;
        in-out property <WallpaperPolicy> snapshot-policy: WallpaperPolicy.daily;
        in-out property <bool> snapshot-extension-update: false;
        in-out property <bool> snapshot-spotlight: false;
        in-out property <bool> snapshot-applied: false;
        in-out property <length> snapshot-width: 1180px;
        in-out property <length> snapshot-height: 680px;
        in-out property <string> snapshot-update-status: "Up to date (v0.1.0)";
        in-out property <UpdateAction> snapshot-update-action: UpdateAction.check;
        in-out property <bool> snapshot-downloading: false;
        in-out property <string> snapshot-proxy-mode: "environment";
        in-out property <string> snapshot-proxy-url: "";

        show-settings: root.snapshot-show-settings;
        settings-page: root.snapshot-settings-page;
        dark-theme: root.snapshot-dark-theme;
        width: root.snapshot-width;
        height: root.snapshot-height;
    }
}

const SNAPSHOT_SIZE: (u32, u32) = (1180, 680);
const INITIAL_SIZE: (u32, u32) = (1180, 594);

#[test]
fn main_window_visual_snapshots() -> Result<(), Box<dyn Error>> {
    let runtime = SnapshotRuntime::builder()
        .clock_mode(ClockMode::Manual)
        .build()?;
    assert_bundled_translations_preserve_wallpaper_metadata()?;
    assert_wallpaper_menu(&runtime)?;
    assert_cold_preview(&runtime)?;
    assert_library_filters(&runtime)?;
    assert_library_anchor(&runtime)?;
    assert_lock_screen_guidance(&runtime)?;
    assert_source_proxy_setup(&runtime)?;
    assert_proxy_close_confirmation(&runtime)?;
    assert_settings_layout(&runtime)?;
    assert_manual_apply_targets_preview(&runtime)?;
    assert_removal_confirmation(&runtime)?;
    assert_preview_fits_image(&runtime)?;
    assert_enlarged_preview(&runtime)?;
    assert_gallery_navigation(&runtime)?;
    assert_preview_retry(&runtime)?;
    assert_library_reports_scrolled_rows(&runtime)?;

    let ui = SnapshotHarness::new()?;
    ui.set_snapshot_height(INITIAL_SIZE.1 as f32);
    runtime.set_size(ui.window(), INITIAL_SIZE, 1.0)?;

    let mode = SnapshotMode::from_env()?.unwrap_or(SnapshotMode::Verify);
    let store = SnapshotStore::new("tests/snapshots", "target/slint-snapshots");

    check_snapshot(
        &runtime,
        &ui,
        "main/default-light",
        INITIAL_SIZE,
        mode,
        &store,
    )?;

    ui.set_snapshot_height(SNAPSHOT_SIZE.1 as f32);
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    ui.set_snapshot_show_settings(true);
    for (page, id) in [
        ("wallpaper", SettingsPage::Wallpaper),
        ("sources", SettingsPage::Sources),
        ("storage", SettingsPage::Storage),
        ("app", SettingsPage::App),
        ("updates", SettingsPage::Updates),
    ] {
        ui.set_snapshot_settings_page(id);
        check_snapshot(
            &runtime,
            &ui,
            &format!("settings/{page}-light"),
            SNAPSHOT_SIZE,
            mode,
            &store,
        )?;

        if id == SettingsPage::Wallpaper {
            ui.set_snapshot_lock_state(LockScreenState::NotInstalled);
            check_snapshot(
                &runtime,
                &ui,
                "settings/wallpaper-setup-light",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_lock_state(LockScreenState::Ready);
        }
        if id == SettingsPage::Storage {
            ui.set_snapshot_removals(37);
            check_snapshot(
                &runtime,
                &ui,
                "settings/storage-confirm-limit",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_removals(0);
        }
        if id == SettingsPage::Updates {
            ui.set_snapshot_update_status("Version v0.2.0 available".into());
            ui.set_snapshot_update_action(UpdateAction::Download);
            check_snapshot(
                &runtime,
                &ui,
                "settings/updates-available-light",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_update_status("Downloading update".into());
            ui.set_snapshot_update_action(UpdateAction::None);
            ui.set_snapshot_downloading(true);
            check_snapshot(
                &runtime,
                &ui,
                "settings/updates-downloading-light",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_downloading(false);
            ui.set_snapshot_update_status("Ready to install v0.2.0".into());
            ui.set_snapshot_update_action(UpdateAction::Install);
            check_snapshot(
                &runtime,
                &ui,
                "settings/updates-ready-light",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_update_status("Restart to use v0.2.0".into());
            ui.set_snapshot_update_action(UpdateAction::Restart);
            check_snapshot(
                &runtime,
                &ui,
                "settings/updates-installed-light",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_update_status("Up to date (v0.1.0)".into());
            ui.set_snapshot_update_action(UpdateAction::Check);
            ui.set_snapshot_proxy_mode("custom".into());
            ui.set_snapshot_proxy_url("http://127.0.0.1:7890".into());
            check_snapshot(
                &runtime,
                &ui,
                "settings/updates-proxy-light",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_dark_theme(true);
            check_snapshot(
                &runtime,
                &ui,
                "settings/updates-proxy-dark",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_dark_theme(false);
            ui.set_snapshot_proxy_mode("environment".into());
            ui.set_snapshot_proxy_url("".into());
        }
        if page == "wallpaper" {
            ui.set_snapshot_policy(WallpaperPolicy::Library);
            ui.set_snapshot_extension_update(true);
            check_snapshot(
                &runtime,
                &ui,
                "settings/wallpaper-update-light",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_extension_update(false);
            ui.set_snapshot_policy(WallpaperPolicy::Daily);
        }
    }

    ui.set_snapshot_settings_page(SettingsPage::Wallpaper);
    ui.set_snapshot_policy(WallpaperPolicy::Desktop);
    ui.set_snapshot_spotlight(true);
    check_snapshot(
        &runtime,
        &ui,
        "settings/wallpaper-spotlight-light",
        SNAPSHOT_SIZE,
        mode,
        &store,
    )?;
    ui.set_snapshot_spotlight(false);
    ui.set_snapshot_policy(WallpaperPolicy::Daily);

    ui.set_snapshot_dark_theme(true);
    ui.set_snapshot_settings_page(SettingsPage::Sources);
    check_snapshot(
        &runtime,
        &ui,
        "settings/sources-dark",
        SNAPSHOT_SIZE,
        mode,
        &store,
    )?;
    ui.set_snapshot_settings_page(SettingsPage::Storage);
    check_snapshot(
        &runtime,
        &ui,
        "settings/storage-dark",
        SNAPSHOT_SIZE,
        mode,
        &store,
    )?;

    ui.set_snapshot_settings_page(SettingsPage::Wallpaper);
    check_snapshot(
        &runtime,
        &ui,
        "settings/wallpaper-dark",
        SNAPSHOT_SIZE,
        mode,
        &store,
    )?;
    ui.set_snapshot_dark_theme(false);
    ui.set_snapshot_extension_update(true);
    ui.set_snapshot_policy(WallpaperPolicy::Library);
    ui.set_snapshot_width(820.0);
    ui.set_snapshot_height(620.0);
    runtime.set_size(ui.window(), (820, 620), 1.0)?;
    check_snapshot(
        &runtime,
        &ui,
        "settings/wallpaper-compact-light",
        (820, 620),
        mode,
        &store,
    )?;
    ui.set_snapshot_width(804.0);
    runtime.set_size(ui.window(), (804, 620), 1.0)?;
    ui.set_snapshot_settings_page(SettingsPage::Updates);
    ui.set_snapshot_proxy_mode("custom".into());
    ui.set_snapshot_proxy_url("http://127.0.0.1:7890".into());
    check_snapshot(
        &runtime,
        &ui,
        "settings/updates-proxy-compact-light",
        (804, 620),
        mode,
        &store,
    )?;
    render_localized_previews(&runtime)?;
    ui.set_snapshot_width(INITIAL_SIZE.0 as f32);
    ui.set_snapshot_height(INITIAL_SIZE.1 as f32);
    runtime.set_size(ui.window(), INITIAL_SIZE, 1.0)?;
    ui.set_snapshot_show_settings(false);
    ui.set_snapshot_applied(true);
    check_snapshot(
        &runtime,
        &ui,
        "main/applied-light",
        INITIAL_SIZE,
        mode,
        &store,
    )?;

    assert_archive_requires_confirmation(&runtime)?;
    assert_history_confirmation(&runtime)?;
    assert_history_limit_confirmation(&runtime)?;
    assert_update_proxy_controls(&runtime)?;
    assert_image_quality_control(&runtime)?;
    assert_provider_controls(&runtime)?;
    assert_caption_language_control(&runtime)?;
    assert_wallpaper_information_controls(&runtime)?;
    assert_auto_wallpaper_requires_a_toggle(&runtime)?;
    Ok(())
}

fn assert_library_filters(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::{Model, ModelExt, ModelRc, VecModel, platform::Key};
    let ui = spotlit::MainWindow::new()?;
    let rows = ModelRc::new(VecModel::from(vec![
        spotlit::WallpaperItem {
            id: "one".into(),
            provider: "bing".into(),
            ..Default::default()
        },
        spotlit::WallpaperItem {
            id: "two".into(),
            provider: "commons".into(),
            favorite: true,
            ..Default::default()
        },
    ]));
    ui.set_favorite_wallpapers(ModelRc::new(rows.clone().filter(|item| item.favorite)));
    ui.set_current_wallpaper(rows.row_data(1).unwrap());
    ui.on_library_index_of(library_index_of);
    ui.set_wallpapers(rows);
    ui.set_library_sources(spotlit::LibrarySources {
        codes: ModelRc::new(VecModel::from(vec![
            "".into(),
            "bing".into(),
            "commons".into(),
        ])),
        labels: ModelRc::new(VecModel::from(vec![
            "All sources".into(),
            "Bing".into(),
            "Commons".into(),
        ])),
    });
    let last_query = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let received = last_query.clone();
    ui.on_filter_library(move |items, provider, query| {
        received.replace(query.to_string());
        ModelRc::new(items.filter(move |item| {
            (provider.is_empty() || provider == item.provider) && item.id.contains(query.as_str())
        }))
    });
    ui.on_wallpaper_navigation_requested(|_| {
        panic!("source navigation must not switch the preview")
    });
    ui.window().show()?;
    runtime.set_size(ui.window(), (764, 480), 1.)?;
    runtime.render(ui.window())?;
    let source = runtime.find_by_id(ui.window(), "library-source")?.bounds();
    let tabs = runtime
        .find_by_id(ui.window(), "filter-favorites")?
        .bounds();
    assert!(source.x >= tabs.x + tabs.width && source.x + source.width < 764.);
    click(runtime, &ui, "library-source")?;
    runtime.press_key(ui.window(), Key::DownArrow)?;
    runtime.press_key(ui.window(), Key::Return)?;
    runtime.render(ui.window())?;
    assert_eq!(ui.get_library_provider(), "bing");
    assert_eq!(ui.get_library_items().row_count(), 1);
    click(runtime, &ui, "search-toggle")?;
    runtime.type_text(ui.window(), "one")?;
    runtime.render(ui.window())?;
    assert_eq!(last_query.borrow().as_str(), "one");
    assert_eq!(ui.get_library_items().row_count(), 1);
    click(runtime, &ui, "filter-favorites")?;
    runtime.render(ui.window())?;
    assert!(ui.get_favorites_only_enabled());
    assert_eq!(ui.get_library_items().row_count(), 0);
    click(runtime, &ui, "clear-search")?;
    runtime.render(ui.window())?;
    assert!(ui.get_search_open() && ui.get_favorites_only_enabled());
    assert_eq!(ui.get_library_provider(), "bing");
    assert!(runtime.find_by_id(ui.window(), "clear-search").is_err());
    runtime.type_text(ui.window(), "two")?;
    runtime.render(ui.window())?;
    assert_eq!(last_query.borrow().as_str(), "two");
    assert!(
        runtime
            .find_by_id(ui.window(), "clear-search")?
            .is_visible()
    );
    click(runtime, &ui, "reset-filters")?;
    runtime.render(ui.window())?;
    assert_eq!(ui.get_library_provider(), "");
    assert!(!ui.get_search_open());
    assert!(!ui.get_favorites_only_enabled());
    assert_eq!(ui.get_library_items().row_count(), 2);

    // Returning should drop only filters that exclude the current photo.
    ui.set_favorites_only_enabled(true);
    ui.set_library_source_index(1);
    ui.set_selected_wallpaper(ui.get_wallpapers().row_data(0).unwrap());
    runtime.render(ui.window())?;
    click(runtime, &ui, "search-toggle")?;
    runtime.type_text(ui.window(), "one")?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "preview-current")?;
    runtime.render(ui.window())?;
    assert_eq!(ui.get_active_wallpaper_id(), "two");
    assert!(!ui.get_search_open());
    assert!(ui.get_favorites_only_enabled());
    assert_eq!(ui.get_library_provider(), "");
    assert!(
        runtime
            .find_by_id(ui.window(), "wallpaper-two")?
            .is_visible()
    );

    ui.set_current_wallpaper(ui.get_wallpapers().row_data(0).unwrap());
    ui.set_selected_wallpaper(ui.get_wallpapers().row_data(1).unwrap());
    ui.set_library_source_index(1);
    click(runtime, &ui, "search-toggle")?;
    runtime.type_text(ui.window(), "one")?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "preview-current")?;
    runtime.render(ui.window())?;
    assert!(ui.get_search_open());
    assert!(!ui.get_favorites_only_enabled());
    assert_eq!(ui.get_library_provider(), "bing");
    assert!(
        runtime
            .find_by_id(ui.window(), "wallpaper-one")?
            .is_visible()
    );
    runtime.press_key(ui.window(), Key::Escape)?;
    ui.set_sources_syncing(true);
    runtime.render(ui.window())?;
    assert_eq!(
        source,
        runtime.find_by_id(ui.window(), "library-source")?.bounds()
    );
    click(runtime, &ui, "sync-progress")?;
    assert_eq!(ui.get_settings_page(), spotlit::SettingsPage::Sources);
    assert!(ui.get_show_settings());
    ui.window().hide()?;
    Ok(())
}

fn assert_library_anchor(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::{Model, ModelRc, VecModel};
    let ui = spotlit::MainWindow::new()?;
    ui.on_library_index_of(library_index_of);
    let model = |first: i32| {
        ModelRc::new(VecModel::from(
            (first..first + 150)
                .map(|i| spotlit::WallpaperItem {
                    id: i.to_string().into(),
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
        ))
    };
    ui.set_wallpapers(model(0));
    ui.set_current_wallpaper(ui.get_wallpapers().row_data(0).unwrap());
    ui.window().show()?;
    runtime.set_size(ui.window(), INITIAL_SIZE, 1.)?;
    runtime.render(ui.window())?;
    for grid in [false, true] {
        if grid {
            click(runtime, &ui, "library-view")?;
            runtime.render(ui.window())?;
        }
        let replace = |first| {
            let anchor = ui.invoke_library_anchor();
            ui.set_wallpapers(model(first));
            ui.invoke_restore_library_anchor(anchor);
        };
        replace(-4);
        runtime.render(ui.window())?;
        assert_eq!(ui.get_library_viewport().first, 0);
        ui.invoke_reveal_library_row(60);
        runtime.render(ui.window())?;
        let before = ui.invoke_library_anchor();
        assert!(before.index > 0);
        replace(-10);
        runtime.render(ui.window())?;
        let after = ui.invoke_library_anchor();
        assert_eq!(after.index, before.index + 6);
        assert_eq!(after.id, before.id);
        assert!((after.inset - before.inset).abs() < 0.001);
        // If the anchor disappears, stay nearby instead of jumping to the start.
        replace(before.index);
        runtime.render(ui.window())?;
        assert_eq!(ui.get_library_viewport().first, after.index);
        ui.set_wallpapers(model(0));
        ui.set_selected_wallpaper(ui.get_wallpapers().row_data(60).unwrap());
        runtime.render(ui.window())?;
        click(runtime, &ui, "preview-current")?;
        runtime.render(ui.window())?;
        assert_eq!(ui.get_library_viewport().first, 0);

        // A sync between Down and Enter must not silently change the candidate.
        let selected = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let received = selected.clone();
        ui.on_wallpaper_selected(move |item| *received.borrow_mut() = item.id.to_string());
        click(runtime, &ui, "search-toggle")?;
        runtime.press_key(ui.window(), slint::platform::Key::DownArrow)?;
        runtime.press_key(ui.window(), slint::platform::Key::DownArrow)?;
        runtime.render(ui.window())?;
        replace(-18);
        runtime.render(ui.window())?;
        assert!(runtime.find_by_id(ui.window(), "wallpaper-1")?.is_visible());
        runtime.press_key(ui.window(), slint::platform::Key::Return)?;
        assert_eq!(&*selected.borrow(), "1");
        runtime.press_key(ui.window(), slint::platform::Key::Escape)?;
        ui.invoke_reveal_library_row(0);
        runtime.render(ui.window())?;
    }
    ui.window().hide()?;
    Ok(())
}

fn assert_library_reports_scrolled_rows(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    let ui = spotlit::MainWindow::new()?;
    let items = (0..100)
        .map(|i| spotlit::WallpaperItem {
            id: i.to_string().into(),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    ui.set_wallpapers(slint::ModelRc::new(slint::VecModel::from(items)));
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    assert_eq!(ui.get_library_viewport().first, 0);
    assert!(ui.get_library_viewport().count > 1);
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(930., 320.),
            delta_x: 0.,
            delta_y: -2800.,
        });
    runtime.advance_time(std::time::Duration::from_millis(400))?;
    runtime.render(ui.window())?;
    assert!(
        ui.get_library_viewport().first > 24,
        "scroll must move the thumbnail window past the initial cache"
    );

    use slint::{
        Model,
        platform::{Key, WindowEvent},
    };
    let open_search = || -> Result<(), Box<dyn Error>> {
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        runtime.press_key(ui.window(), 'f')?;
        ui.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
        assert!(ui.get_search_open());
        Ok(())
    };
    let browse_first = ui.get_library_viewport().first;
    let query_seen = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let received = query_seen.clone();
    ui.on_filter_library(move |_, _, q| {
        received.replace(q.to_string());
        Default::default()
    });
    ui.on_wallpaper_sync_requested(|_| panic!("typing in search must not apply a wallpaper"));
    ui.on_favorite_toggled(|_, _| panic!("typing in search must not favorite a wallpaper"));
    open_search()?;
    for ch in ["d", "f", "s"] {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: ch.into() });
    }
    runtime.render(ui.window())?;
    assert_eq!(ui.get_library_items().row_count(), 0);
    assert_eq!(query_seen.borrow().as_str(), "dfs");
    let empty = runtime.find_by_id(ui.window(), "search-empty")?;
    let search = runtime.find_by_id(ui.window(), "library-search")?;
    let tabs = runtime.find_by_id(ui.window(), "filter-favorites")?;
    assert!(tabs.is_visible() && empty.is_visible() && search.is_visible());
    assert!(tabs.bounds().y + tabs.bounds().height <= search.bounds().y);
    assert!(empty.bounds().y >= search.bounds().y + search.bounds().height);
    assert!(empty.bounds().y + empty.bounds().height <= SNAPSHOT_SIZE.1 as f32);
    open_search()?;
    runtime.type_text(ui.window(), "sea")?;
    runtime.render(ui.window())?;
    assert_eq!(query_seen.borrow().as_str(), "sea");
    click(runtime, &ui, "clear-search")?;
    runtime.render(ui.window())?;
    assert!(ui.get_search_open());
    assert_eq!(ui.get_library_viewport().first, browse_first);
    runtime.type_text(ui.window(), "dfs")?;
    runtime.render(ui.window())?;
    assert_eq!(ui.get_library_items().row_count(), 0);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Escape.into(),
    });
    runtime.render(ui.window())?;
    assert!(!ui.get_search_open());
    assert_eq!(ui.get_library_viewport().first, browse_first);

    open_search()?;
    runtime.type_text(ui.window(), "sea")?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "filter-favorites")?;
    runtime.render(ui.window())?;
    assert!(ui.get_search_open() && ui.get_favorites_only_enabled());
    runtime.type_text(ui.window(), "s")?;
    runtime.render(ui.window())?;
    assert_eq!(query_seen.borrow().as_str(), "seas");
    click(runtime, &ui, "filter-all")?;
    ui.window().dispatch_event(WindowEvent::KeyPressRepeated {
        text: Key::Escape.into(),
    });
    assert!(
        ui.get_search_open(),
        "a held Escape cannot dismiss another layer"
    );
    runtime.press_key(ui.window(), Key::Escape)?;
    runtime.render(ui.window())?;
    assert!(!ui.get_search_open() && !ui.get_favorites_only_enabled());

    let step = std::rc::Rc::new(std::cell::Cell::new(0));
    let received = step.clone();
    ui.on_wallpaper_navigation_requested(move |delta| received.set(delta));
    ui.invoke_reveal_library_row(0);
    runtime.render(ui.window())?;
    assert_eq!(ui.get_library_viewport().first, 0);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::PageDown.into(),
    });
    let normal_step = step.get();
    runtime.set_size(ui.window(), (1180, 920), 1.0)?;
    runtime.render(ui.window())?;
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::PageDown.into(),
    });
    assert!(normal_step > 1 && step.get() > normal_step);
    ui.invoke_reveal_library_row(90);
    runtime.render(ui.window())?;
    let viewport = ui.get_library_viewport();
    assert!((viewport.first..viewport.first + viewport.count).contains(&90));

    let selected = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let received = selected.clone();
    ui.on_wallpaper_selected(move |item| *received.borrow_mut() = item.id.to_string());
    ui.on_filter_library(|items, _, query| {
        use slint::ModelExt;
        slint::ModelRc::new(items.filter(move |item| item.id.starts_with(query.as_str())))
    });
    ui.set_archive_status(spotlit::ArchiveStatus {
        phase: spotlit::ArchivePhase::Running,
        processed: 90,
        total: 100,
        ..Default::default()
    });
    for (size, columns) in [
        (SNAPSHOT_SIZE, 1),
        ((960, 1000), 2),
        ((1280, 1350), 3),
        ((764, 800), 2),
    ] {
        ui.invoke_reveal_library_row(50);
        runtime.render(ui.window())?;
        let first = ui.get_library_viewport().first;
        resize_window(runtime, ui.window(), size)?;
        runtime.render(ui.window())?;
        let resized = ui.get_library_viewport();
        assert!(
            (resized.first..resized.first + resized.count).contains(&first),
            "lost item {first} after resizing to {size:?}: {resized:?}"
        );
        runtime.press_key(ui.window(), Key::DownArrow)?;
        assert_eq!(step.get(), columns);
        runtime.press_key(ui.window(), Key::RightArrow)?;
        assert_eq!(step.get(), 1);
        ui.invoke_reveal_library_row(99);
        runtime.render(ui.window())?;
        let viewport = ui.get_library_viewport();
        assert_eq!(viewport.first % columns, 0);
        assert!((viewport.first..viewport.first + viewport.count).contains(&99));
        click(runtime, &ui, "wallpaper-99")?;
        assert_eq!(&*selected.borrow(), "99");

        // Typing and moving the candidate must not change the preview until Enter.
        open_search()?;
        runtime.type_text(ui.window(), "1")?;
        runtime.render(ui.window())?;
        assert_eq!(ui.get_library_items().row_count(), 11);
        let progress = runtime
            .find_by_id(ui.window(), "archive-progress")?
            .bounds();
        let field = runtime.find_by_id(ui.window(), "library-search")?.bounds();
        let toggle = runtime.find_by_id(ui.window(), "search-toggle")?.bounds();
        assert!(field.width >= 180.);
        assert!(field.y >= progress.y + progress.height || progress.x + progress.width <= field.x);
        assert!(progress.y >= toggle.y + toggle.height || progress.x + progress.width <= toggle.x);
        runtime.press_key(ui.window(), Key::UpArrow)?;
        runtime.render(ui.window())?;
        assert!(
            runtime
                .find_by_id(ui.window(), "wallpaper-19")?
                .is_visible()
        );
        runtime.press_key(ui.window(), Key::DownArrow)?;
        assert_eq!(&*selected.borrow(), "99");
        runtime.press_key(ui.window(), Key::Escape)?;
        runtime.render(ui.window())?;
        assert_eq!(ui.get_library_viewport().first, viewport.first);
        assert_eq!(&*selected.borrow(), "99");

        click(runtime, &ui, "search-toggle")?;
        assert!(ui.get_search_open());
        runtime.type_text(ui.window(), "1")?;
        runtime.press_key(ui.window(), Key::DownArrow)?;
        runtime.press_key(ui.window(), Key::DownArrow)?;
        assert_eq!(&*selected.borrow(), "99");
        runtime.press_key(ui.window(), Key::Return)?;
        runtime.render(ui.window())?;
        assert_eq!(&*selected.borrow(), "10");
        assert!(
            runtime
                .find_by_id(ui.window(), "wallpaper-10")?
                .is_visible()
        );
        click(runtime, &ui, "search-toggle")?;
        assert!(!ui.get_search_open());
    }
    ui.window().hide()?;
    Ok(())
}

fn assert_preview_fits_image(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    const MARKS: [[u8; 3]; 4] = [[232, 60, 68], [24, 138, 66], [48, 90, 192], [250, 182, 54]];
    let marked_image = |w, h| {
        let mut buffer = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(w, h);
        let (pixels, _) = buffer.make_mut_bytes().as_chunks_mut::<3>();
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            let corner = (x < w / 8 || x >= w - w / 8) && (y < h / 8 || y >= h - h / 8);
            let index = usize::from(x >= w / 2) + 2 * usize::from(y >= h / 2);
            *pixel = if corner { MARKS[index] } else { [76, 92, 100] };
        }
        slint::Image::from_rgb8(buffer)
    };
    let ui = spotlit::MainWindow::new()?;
    assert_eq!(runtime.use_preferred_size(ui.window(), 1.0)?, INITIAL_SIZE);
    ui.set_current_wallpaper(spotlit::WallpaperItem {
        id: "test-preview".into(),
        title: "Preview".into(),
        caption: "Lake Tahoe, California, United States".into(),
        credit: "© A. Example / Agency".into(),
        thumbnail: marked_image(320, 180),
        thumbnail_ready: true,
        ..Default::default()
    });
    let applied = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let received = applied.clone();
    ui.on_wallpaper_sync_requested(move |id| *received.borrow_mut() = id.to_string());
    ui.window().show()?;

    // Expected full-photo bounds in logical pixels, independent of the Slint bindings.
    for (size, selected, bounds, details) in [
        (INITIAL_SIZE, None, (14, 14, 796, 448), false),
        ((1400, 560), Some((240, 180)), (233, 14, 552, 414), false),
        ((900, 650), Some((180, 320)), (158, 14, 261, 464), false),
        ((804, 480), Some((480, 160)), (14, 84, 460, 153), true),
        ((960, 1000), None, (14, 14, 932, 524), false),
        ((1280, 1350), None, (14, 14, 1252, 704), false),
        ((2560, 1440), None, (14, 66, 2114, 1189), false),
    ] {
        resize_window(runtime, ui.window(), size)?;
        if let Some((w, h)) = selected {
            ui.set_selected_wallpaper(spotlit::WallpaperItem {
                id: "selected-preview".into(),
                title: "Another wallpaper".into(),
                caption: if details {
                    Default::default()
                } else {
                    "A long place name, ".repeat(12).into()
                },
                credit: "© Photographer / Picture Library".into(),
                thumbnail: marked_image(w, h),
                thumbnail_ready: true,
                ..Default::default()
            });
        } else {
            ui.set_selected_wallpaper(Default::default());
        }
        let frame = runtime.render(ui.window())?;
        let rgb = |x: usize, y: usize| {
            let offset = 4 * (y * frame.width() as usize + x);
            &frame.rgba8()[offset..offset + 3]
        };
        let (x, y, w, h) = bounds;
        for (index, mark) in MARKS.iter().enumerate() {
            let px = if index % 2 == 0 {
                x + w / 16
            } else {
                x + w - w / 16
            };
            let py = if index < 2 {
                y + h / 16
            } else {
                y + h - h / 16
            };
            assert_eq!(rgb(px, py), mark, "corner {index} at {size:?}");
        }
        assert_eq!(
            rgb(x + w / 2, y + h + 3),
            [243, 244, 246],
            "no bottom frame"
        );
        if x > 14 {
            assert_eq!(rgb(x - 16, y + h / 2), [243, 244, 246], "no side letterbox");
        }
        assert_eq!(
            frame.dimensions(),
            size,
            "selection must not resize the window"
        );
        let credit = runtime.find_by_id(ui.window(), "preview-credit")?;
        assert!(credit.is_visible());
        let credit = credit.bounds();
        let title = runtime.find_by_id(ui.window(), "preview-title")?.bounds();
        if details {
            assert_eq!(credit.y, title.y + title.height + 4.);
        } else {
            let caption = runtime.find_by_id(ui.window(), "preview-caption")?.bounds();
            assert!(caption.y + caption.height <= credit.y);
        }
        let toolbar = runtime.find_by_id(ui.window(), "preview-apply")?.bounds();
        assert!(credit.y >= toolbar.y + toolbar.height || credit.y + credit.height <= toolbar.y);
        assert!(credit.y + credit.height <= size.1 as f32);
        if size == INITIAL_SIZE || details || size.0 < size.1 {
            let photo = runtime.find_by_id(ui.window(), "preview-image")?.bounds();
            click(runtime, &ui, "preview-details")?;
            assert!(ui.get_show_current_details());
            ui.set_action_feedback_text("Status".into());
            runtime.render(ui.window())?;
            let status = runtime.find_by_id(ui.window(), "preview-status")?.bounds();
            assert!(credit.y + credit.height <= status.y);
            assert_eq!(
                photo,
                runtime.find_by_id(ui.window(), "preview-image")?.bounds()
            );
            let panel = runtime
                .find_by_id(ui.window(), "wallpaper-details")?
                .bounds();
            assert!(panel.x >= photo.x + photo.width || panel.y >= status.y + status.height);
            assert!(panel.x + panel.width <= size.0 as f32);
            assert!(panel.y + panel.height <= size.1 as f32);
            click(runtime, &ui, "preview-remove")?;
            assert!(!ui.get_pending_remove_id().is_empty());
            runtime.press_key(ui.window(), slint::platform::Key::Escape)?;
            assert!(ui.get_show_current_details());
            assert!(ui.get_pending_remove_id().is_empty());
            click(runtime, &ui, "details-close")?;
            assert!(!ui.get_show_current_details());
            ui.set_action_feedback_text("".into());
        }
        if size == (804, 480) {
            click(runtime, &ui, "preview-apply")?;
            assert_eq!(&*applied.borrow(), "selected-preview");
            ui.set_sync_pending_id(Default::default());
        }
        if size.0 < size.1 {
            let title = runtime.find_by_id(ui.window(), "preview-title")?.bounds();
            let filter = runtime.find_by_id(ui.window(), "filter-all")?.bounds();
            assert!((title.y - (y + h) as f32 - 12.).abs() < 1.);
            assert!(filter.y > title.y + title.height);
        }
    }

    resize_window(runtime, ui.window(), INITIAL_SIZE)?;
    runtime.render(ui.window())?;
    let apply = runtime.find_by_id(ui.window(), "preview-apply")?.bounds();
    for ready in [false, true] {
        ui.set_current_wallpaper(spotlit::WallpaperItem {
            caption: Default::default(),
            credit: Default::default(),
            thumbnail: if ready {
                marked_image(320, 180)
            } else {
                Default::default()
            },
            thumbnail_ready: ready,
            ..ui.get_current_wallpaper()
        });
        runtime.render(ui.window())?;
        assert_eq!(
            runtime.find_by_id(ui.window(), "preview-apply")?.bounds(),
            apply
        );
    }
    ui.set_current_wallpaper(spotlit::WallpaperItem {
        thumbnail: marked_image(180, 320),
        caption: "Rocky Mountains, Colorado, United States".into(),
        credit: "© Photographer / Picture Library".into(),
        description: "Mountain panorama, Colorado, United States. "
            .repeat(24)
            .into(),
        ..ui.get_current_wallpaper()
    });
    runtime.render(ui.window())?;
    assert_eq!(
        runtime.find_by_id(ui.window(), "preview-apply")?.bounds(),
        apply
    );
    click(runtime, &ui, "preview-details")?;
    runtime.render(ui.window())?;
    let full = runtime.find_by_id(ui.window(), "details-description")?;
    let remove = runtime.find_by_id(ui.window(), "preview-remove")?;
    assert!(full.bounds().height > 40.);
    runtime.scroll(&full, 0., -1000.)?;
    runtime.advance_time(std::time::Duration::from_millis(400))?;
    runtime.render(ui.window())?;
    let scrolled = runtime.find_by_id(ui.window(), "details-description")?;
    assert!(scrolled.bounds().y < full.bounds().y);
    assert!(scrolled.bounds().y + scrolled.bounds().height <= remove.bounds().y);
    runtime.press_key(ui.window(), slint::platform::Key::Home)?;
    runtime.render(ui.window())?;
    assert_eq!(
        runtime
            .find_by_id(ui.window(), "details-description")?
            .bounds(),
        full.bounds()
    );
    runtime.press_key(ui.window(), slint::platform::Key::Escape)?;
    runtime.render(ui.window())?;
    let divider = runtime.find_by_id(ui.window(), "library-divider")?;
    let origin = divider.center();
    runtime.press(&divider)?;
    runtime.move_pointer(
        ui.window(),
        slint::LogicalPosition::new(origin.x - 80., origin.y),
    )?;
    runtime.render(ui.window())?;
    let moved = runtime.find_by_id(ui.window(), "library-divider")?;
    runtime.release(&moved)?;
    assert!(
        (moved.center().x - origin.x + 80.).abs() < 1.,
        "divider tracks drag"
    );
    runtime.double_click(&moved)?;
    runtime.render(ui.window())?;
    assert_eq!(
        runtime.find_by_id(ui.window(), "library-divider")?.center(),
        origin
    );
    ui.window().hide()?;
    if let Some(path) = std::env::var_os("SPOTLIT_TEST_WALLPAPER") {
        let path = std::path::Path::new(&path);
        let ui = spotlit::MainWindow::new()?;
        ui.window().show()?;
        let photo = slint::Image::load_from_path(path)?;
        let date = jiff::tz::TimeZone::system()
            .to_datetime(jiff::Timestamp::try_from(path.metadata()?.modified()?)?)
            .date();
        let item = spotlit::WallpaperItem {
            id: "photo".into(),
            image_path: path.to_string_lossy().as_ref().into(),
            title: spotlit::WallpaperItem::local_title(path)
                .unwrap_or_default()
                .into(),
            list_subtitle: format!("{}×{} · {date}", photo.size().width, photo.size().height)
                .into(),
            details: format!("{} x {}", photo.size().width, photo.size().height).into(),
            thumbnail: photo.clone(),
            thumbnail_ready: true,
            ..Default::default()
        };
        ui.set_current_wallpaper(item.clone());
        let mut photos = vec![item];
        if let Some(paths) = std::env::var_os("SPOTLIT_TEST_THUMBNAILS") {
            for path in std::env::split_paths(&paths) {
                photos.push(spotlit::WallpaperItem {
                    id: photos.len().to_string().into(),
                    title: spotlit::WallpaperItem::local_title(&path)
                        .unwrap_or_default()
                        .into(),
                    thumbnail: slint::Image::load_from_path(&path)?,
                    thumbnail_ready: true,
                    favorite: photos.len() == 3,
                    ..Default::default()
                });
            }
        }
        ui.set_wallpapers(slint::ModelRc::new(slint::VecModel::from(photos)));
        ui.on_library_index_of(library_index_of);
        let output = std::path::Path::new("target/slint-snapshots/main");
        std::fs::create_dir_all(output)?;
        for (name, size, language, dark) in [
            ("wallpaper-preview", INITIAL_SIZE, "en", false),
            ("wallpaper-compact", (804, 480), "de", true),
            ("wallpaper-zh-CN", INITIAL_SIZE, "zh-CN", false),
        ] {
            slint::select_bundled_translation(language)?;
            ui.set_dark_theme(dark);
            resize_window(runtime, ui.window(), size)?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}.png")))?;
            open_context_menu(runtime, ui.window(), "preview-image")?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}-menu.png")))?;
            runtime.press_key(ui.window(), slint::platform::Key::Escape)?;
            runtime.render(ui.window())?;
            click(runtime, &ui, "preview-image")?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}-viewer.png")))?;
            click(runtime, &ui, "viewer-zoom-in")?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}-zoom.png")))?;
            ui.set_preview_frame(spotlit::PreviewFrame {
                id: ui.get_active_wallpaper_id(),
                failed_path: ui.get_preview_source(),
                ..Default::default()
            });
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}-retry.png")))?;
            click(runtime, &ui, "preview-retry")?;
            runtime.press_key(ui.window(), slint::platform::Key::Escape)?;
            runtime.render(ui.window())?;
            click(runtime, &ui, "preview-details")?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}-details.png")))?;
            click(runtime, &ui, "preview-remove")?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}-remove.png")))?;
            runtime.press_key(ui.window(), slint::platform::Key::Escape)?;
            runtime.press_key(ui.window(), slint::platform::Key::Escape)?;
            runtime.render(ui.window())?;
            click(runtime, &ui, "library-view")?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}-grid.png")))?;
            click(runtime, &ui, "library-view")?;
            click(runtime, &ui, "filter-favorites")?;
            click(runtime, &ui, "search-toggle")?;
            runtime.type_text(ui.window(), "Aurora")?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}-no-results.png")))?;
            click(runtime, &ui, "reset-filters")?;
        }
        slint::select_bundled_translation("en")?;
        ui.window().hide()?;
    }
    Ok(())
}

fn library_index_of(items: slint::ModelRc<spotlit::WallpaperItem>, id: slint::SharedString) -> i32 {
    use slint::Model;
    items
        .iter()
        .position(|item| item.id == id)
        .map_or(-1, |i| i as i32)
}

fn assert_enlarged_preview(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::{Model, ModelRc, VecModel, platform::Key};
    let ui = spotlit::MainWindow::new()?;
    let items = ModelRc::new(VecModel::from(
        (0..60)
            .map(|i| {
                let mut buffer = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(160, 90);
                buffer.make_mut_bytes().fill(48 + i);
                spotlit::WallpaperItem {
                    id: i.to_string().into(),
                    preview_path: format!("thumb-{i}.jpg").into(),
                    image_path: format!("photo-{i}.jpg").into(),
                    thumbnail: slint::Image::from_rgb8(buffer),
                    thumbnail_ready: true,
                    ..Default::default()
                }
            })
            .collect::<Vec<_>>(),
    ));
    ui.set_current_wallpaper(items.row_data(0).unwrap());
    ui.set_wallpapers(items);
    ui.on_library_index_of(library_index_of);
    let weak = ui.as_weak();
    ui.on_wallpaper_navigation_requested(move |delta| {
        let ui = weak.unwrap();
        let row = library_index_of(ui.get_library_items(), ui.get_active_wallpaper_id()) + delta;
        ui.set_selected_wallpaper(ui.get_library_items().row_data(row as usize).unwrap());
        ui.invoke_reveal_library_row(row);
    });
    ui.on_wallpaper_sync_requested(|_| panic!("viewer must not apply a wallpaper"));
    let weak = ui.as_weak();
    ui.on_favorite_toggled(move |id, value| {
        let ui = weak.unwrap();
        assert_eq!(id, ui.get_active_wallpaper_id());
        let mut selected = ui.get_selected_wallpaper();
        selected.favorite = value;
        ui.set_selected_wallpaper(selected);
        ui.set_favorite_pending_id(Default::default());
    });
    ui.window().show()?;
    for size in [INITIAL_SIZE, (764, 480), (960, 1000), (2560, 1440)] {
        resize_window(runtime, ui.window(), size)?;
        ui.set_selected_wallpaper(ui.get_wallpapers().row_data(35).unwrap());
        runtime.render(ui.window())?;
        ui.invoke_reveal_library_row(35);
        runtime.render(ui.window())?;
        let first = ui.get_library_viewport().first;
        assert!(first > 0);
        let source = ui.get_preview_source();
        assert_eq!(
            source,
            if size.0 > 2000 {
                "photo-35.jpg"
            } else {
                "thumb-35.jpg"
            }
        );
        click(runtime, &ui, "preview-image")?;
        let frame = runtime.render(ui.window())?;
        assert!(ui.get_preview_expanded());
        assert_eq!(ui.get_preview_source(), "photo-35.jpg");
        let bounds = runtime.find_by_id(ui.window(), "preview-image")?.bounds();
        let (width, height) = (size.0 as f32, size.1 as f32);
        assert!((bounds.width - width.min(height * 16. / 9.)).abs() < 1.);
        assert!((bounds.height - height.min(width * 9. / 16.)).abs() < 1.);
        let center = 4 * ((size.1 / 2 * size.0 + size.0 / 2) as usize);
        assert_eq!(frame.rgba8()[center], 83);
        if size == INITIAL_SIZE {
            assert_viewer_controls(runtime, &ui)?;
        }
        runtime.press_key(ui.window(), 's')?;
        runtime.press_key(ui.window(), Key::Delete)?;
        assert!(ui.get_pending_remove_id().is_empty());
        runtime.press_key(ui.window(), Key::Escape)?;
        runtime.render(ui.window())?;
        assert!(!ui.get_preview_expanded());
        assert_eq!(ui.get_library_viewport().first, first);
        assert_eq!(ui.get_preview_source(), source);
        click(runtime, &ui, "preview-details")?;
        runtime.render(ui.window())?;
        assert!(ui.get_show_current_details());
        click(runtime, &ui, "preview-expand")?;
        runtime.render(ui.window())?;
        assert!(ui.get_preview_expanded());
        assert!(
            !runtime
                .find_by_id(ui.window(), "wallpaper-details")
                .is_ok_and(|panel| panel.is_visible())
        );
        click(runtime, &ui, "viewer-zoom-in")?;
        runtime.render(ui.window())?;
        assert!(
            runtime
                .find_by_id(ui.window(), "preview-image")?
                .bounds()
                .width
                > bounds.width
        );
        click(runtime, &ui, "viewer-next")?;
        runtime.render(ui.window())?;
        assert_eq!(ui.get_active_wallpaper_id(), "36");
        assert_eq!(
            runtime.find_by_id(ui.window(), "preview-image")?.bounds(),
            bounds
        );
        runtime.press_key(ui.window(), Key::LeftArrow)?;
        runtime.render(ui.window())?;
        assert_eq!(ui.get_active_wallpaper_id(), "35");
        click(runtime, &ui, "viewer-close")?;
        assert!(!ui.get_preview_expanded());
        assert_eq!(ui.get_active_wallpaper_id(), "35");
        runtime.render(ui.window())?;
        assert!(
            runtime
                .find_by_id(ui.window(), "wallpaper-details")?
                .is_visible()
        );
        click(runtime, &ui, "details-next")?;
        runtime.render(ui.window())?;
        assert_eq!(ui.get_active_wallpaper_id(), "36");
        assert!(ui.get_show_current_details());
        runtime.press_key(ui.window(), Key::LeftArrow)?;
        runtime.render(ui.window())?;
        assert_eq!(ui.get_active_wallpaper_id(), "35");
        assert!(ui.get_show_current_details());
        click(runtime, &ui, "details-close")?;
        runtime.press_key(ui.window(), ' ')?;
        assert!(ui.get_preview_expanded());
        runtime.press_key(ui.window(), ' ')?;
        assert!(!ui.get_preview_expanded());
    }
    // The disabled arrow still shields the image from a second click at the edge.
    resize_window(runtime, ui.window(), INITIAL_SIZE)?;
    let mut last = ui.get_wallpapers().row_data(59).unwrap();
    last.title = "Long title ".repeat(50).into();
    last.favorite = true;
    ui.set_selected_wallpaper(last.clone());
    runtime.render(ui.window())?;
    runtime.press_key(ui.window(), ' ')?;
    runtime.render(ui.window())?;
    let next = runtime.find_by_id(ui.window(), "viewer-next")?;
    assert!(next.is_visible() && !next.is_enabled());
    double_click_at(runtime, ui.window(), next.center())?;
    assert!(ui.get_preview_expanded());
    let bar = runtime.find_by_id(ui.window(), "viewer-toolbar")?.bounds();
    let star = runtime.find_by_id(ui.window(), "viewer-favorite")?.bounds();
    assert!(star.x + star.width <= bar.x + bar.width);
    ui.set_favorite_wallpapers(ModelRc::new(VecModel::from(vec![last])));
    ui.set_favorites_only_enabled(true);
    runtime.render(ui.window())?;
    for arrow in ["viewer-previous", "viewer-next"] {
        assert!(
            !runtime
                .find_by_id(ui.window(), arrow)
                .is_ok_and(|button| button.is_visible())
        );
    }
    let weak = ui.as_weak();
    ui.on_favorite_toggled(move |id, checked| {
        assert_eq!(id, "59");
        assert!(!checked);
        weak.unwrap().set_favorite_wallpapers(Default::default());
    });
    runtime.render(ui.window())?;
    click(runtime, &ui, "viewer-favorite")?;
    runtime.render(ui.window())?;
    assert!(!ui.get_preview_expanded());
    assert!(ui.get_favorites_only_enabled());
    ui.window().hide()?;
    Ok(())
}

fn assert_viewer_controls(
    runtime: &SnapshotRuntime,
    ui: &spotlit::MainWindow,
) -> Result<(), Box<dyn Error>> {
    use slint::{
        LogicalPosition,
        platform::{PointerEventButton, WindowEvent},
    };
    let window = ui.window();
    let photo = || {
        runtime
            .find_by_id(window, "preview-image")
            .map(|image| image.bounds())
    };
    let fit = photo()?;
    let position = LogicalPosition::new(735., 175.);
    runtime.move_pointer(window, position)?;
    window.dispatch_event(WindowEvent::PointerScrolled {
        position,
        delta_x: 0.,
        delta_y: 120.,
    });
    runtime.render(window)?;
    let zoom = photo()?;
    assert!(zoom.width > fit.width);
    let scale = zoom.width / fit.width;
    assert!(((position.x - fit.x) * scale + zoom.x - position.x).abs() < 1.);
    assert!(((position.y - fit.y) * scale + zoom.y - position.y).abs() < 1.);

    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    let end = LogicalPosition::new(850., 215.);
    runtime.move_pointer(window, end)?;
    window.dispatch_event(WindowEvent::PointerReleased {
        position: end,
        button,
    });
    runtime.render(window)?;
    let moved = photo()?;
    assert!((moved.x - zoom.x - 115.).abs() < 1.);
    assert!((moved.y - zoom.y - 40.).abs() < 1.);
    assert!(ui.get_preview_expanded());
    ui.set_preview_frame(spotlit::PreviewFrame {
        id: ui.get_active_wallpaper_id(),
        path: ui.get_preview_source(),
        image: slint::Image::from_rgb8(slint::SharedPixelBuffer::new(640, 360)),
        ..Default::default()
    });
    runtime.render(window)?;
    assert_eq!(
        photo()?,
        moved,
        "higher resolution must not reset pan or zoom"
    );
    ui.set_preview_frame(Default::default());
    click(runtime, ui, "viewer-fit")?;
    runtime.render(window)?;
    assert_eq!(photo()?, fit);
    runtime.press_key(window, '+')?;
    runtime.render(window)?;
    assert!(photo()?.width > fit.width);
    runtime.press_key(window, '0')?;
    runtime.render(window)?;
    assert_eq!(photo()?, fit);
    click(runtime, ui, "viewer-favorite")?;
    runtime.render(window)?;
    assert!(ui.get_active_wallpaper().favorite);
    runtime.press_key(window, 'f')?;
    runtime.render(window)?;
    assert!(!ui.get_active_wallpaper().favorite);
    assert!(ui.get_preview_expanded());

    runtime.move_pointer(window, position)?;
    runtime.advance_time(std::time::Duration::from_secs(3))?;
    runtime.render(window)?;
    assert!(
        !runtime
            .find_by_id(window, "viewer-toolbar")
            .is_ok_and(|bar| bar.is_visible())
    );
    runtime.move_pointer(window, end)?;
    runtime.render(window)?;
    assert!(runtime.find_by_id(window, "viewer-toolbar")?.is_visible());
    Ok(())
}

fn assert_gallery_navigation(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::{Model, ModelExt, ModelRc, VecModel, platform::Key};
    let ui = spotlit::MainWindow::new()?;
    let thumbnail = slint::Image::from_rgb8(slint::SharedPixelBuffer::new(160, 90));
    ui.set_wallpapers(ModelRc::new(VecModel::from(
        (0..100)
            .map(|index| spotlit::WallpaperItem {
                id: index.to_string().into(),
                image_path: format!("{index}.jpg").into(),
                thumbnail: thumbnail.clone(),
                thumbnail_ready: true,
                favorite: index == 51,
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )));
    ui.set_current_wallpaper(ui.get_wallpapers().row_data(0).unwrap());
    let weak = ui.as_weak();
    ui.on_wallpaper_selected(move |item| weak.unwrap().set_selected_wallpaper(item));
    ui.on_library_index_of(library_index_of);
    ui.on_filter_library(|items, _, query| {
        ModelRc::new(items.filter(move |item| item.id.starts_with(query.as_str())))
    });
    let direction = std::rc::Rc::new(std::cell::Cell::new(0));
    let received = direction.clone();
    ui.on_wallpaper_navigation_requested(move |delta| received.set(delta));
    let favorite = std::rc::Rc::new(std::cell::Cell::new(false));
    let received = favorite.clone();
    ui.on_favorite_toggled(move |id, checked| {
        assert_eq!(id, "51");
        assert!(!checked);
        received.set(true);
    });
    ui.window().show()?;
    let cell = |i| runtime.find_by_id(ui.window(), &format!("wallpaper-{i}"));
    for (size, columns) in [(INITIAL_SIZE, 2), ((764, 480), 2), ((960, 1000), 6)] {
        resize_window(runtime, ui.window(), size)?;
        runtime.render(ui.window())?;
        ui.invoke_reveal_library_row(50);
        runtime.render(ui.window())?;
        click(runtime, &ui, "wallpaper-50")?;
        runtime.press_key(ui.window(), ' ')?;
        assert!(
            ui.get_preview_expanded(),
            "clicking a row must not swallow Space"
        );
        runtime.press_key(ui.window(), Key::Escape)?;
        runtime.render(ui.window())?;
        let before = ui.get_library_viewport().first;
        click(runtime, &ui, "library-view")?;
        runtime.render(ui.window())?;
        let viewport = ui.get_library_viewport();
        assert!((viewport.first..viewport.first + viewport.count).contains(&before));
        assert_eq!(ui.get_active_wallpaper_id(), "50");
        runtime.press_key(ui.window(), Key::DownArrow)?;
        assert_eq!(direction.get(), columns);
        runtime.press_key(ui.window(), Key::RightArrow)?;
        assert_eq!(direction.get(), 1);
        ui.invoke_reveal_library_row(51);
        runtime.render(ui.window())?;
        let a = cell(50)?.bounds();
        let b = cell(51)?.bounds();
        assert!(a.width > 120. && a.height >= 70.);
        assert!(a.x + a.width <= b.x + 0.5 && a.y == b.y);
        double_click_at(
            runtime,
            ui.window(),
            slint::LogicalPosition::new(b.x + b.width / 2., b.y + b.height / 2.),
        )?;
        assert!(ui.get_preview_expanded());
        assert_eq!(ui.get_active_wallpaper_id(), "51");
        runtime.press_key(ui.window(), Key::Escape)?;
        runtime.render(ui.window())?;
        click(runtime, &ui, "wallpaper-50")?;
        runtime.render(ui.window())?;
        favorite.set(false);
        click(runtime, &ui, "favorite-51")?;
        assert!(favorite.get());
        assert_eq!(ui.get_active_wallpaper_id(), "50");
        ui.set_favorite_pending_id(Default::default());
        ui.invoke_reveal_library_row(0);
        runtime.render(ui.window())?;
        click(runtime, &ui, "wallpaper-7")?;
        click(runtime, &ui, "library-view")?;
        runtime.render(ui.window())?;
        let visible = ui.get_library_viewport();
        assert!(
            (visible.first..visible.first + visible.count).contains(&7),
            "selection lost on reflow at {size:?}: {visible:?}"
        );
        click(runtime, &ui, "library-view")?;
        runtime.render(ui.window())?;
        click(runtime, &ui, "search-toggle")?;
        runtime.type_text(ui.window(), "5")?;
        runtime.render(ui.window())?;
        assert_eq!(ui.get_library_items().row_count(), 11);
        click(runtime, &ui, "wallpaper-51")?;
        assert_eq!(ui.get_active_wallpaper_id(), "51");
        let anchor = ui.invoke_library_anchor();
        runtime.press_key(ui.window(), 'd')?;
        runtime.render(ui.window())?;
        assert!(ui.get_show_current_details());
        runtime.press_key(ui.window(), Key::Escape)?;
        runtime.render(ui.window())?;
        assert!(!ui.get_show_current_details());
        assert!(ui.get_search_open());
        assert_eq!(ui.invoke_library_anchor(), anchor);
        for expanded in [true, false] {
            runtime.press_key(ui.window(), ' ')?;
            runtime.render(ui.window())?;
            assert_eq!(ui.get_preview_expanded(), expanded);
            assert!(ui.get_search_open());
        }
        click(runtime, &ui, "library-view")?;
        runtime.render(ui.window())?;
        assert_eq!(ui.get_library_items().row_count(), 11);
        assert_eq!(ui.get_active_wallpaper_id(), "51");
        runtime.press_key(ui.window(), Key::Escape)?;
        runtime.render(ui.window())?;
        assert!(!ui.get_search_open());
        let visible = ui.get_library_viewport();
        assert!((visible.first..visible.first + visible.count).contains(&51));
    }
    ui.window().hide()?;
    Ok(())
}

fn open_context_menu(
    runtime: &SnapshotRuntime,
    window: &slint::Window,
    element: &str,
) -> Result<(), Box<dyn Error>> {
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = runtime.find_by_id(window, element)?.center();
    let button = PointerEventButton::Right;
    runtime.move_pointer(window, position)?;
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    runtime.render(window)?;
    Ok(())
}

fn assert_wallpaper_menu(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::{ModelRc, VecModel, platform::Key};
    use std::{cell::RefCell, rc::Rc};

    let ui = spotlit::MainWindow::new()?;
    let window = ui.window();
    let photo = |id: &str| spotlit::WallpaperItem {
        id: id.into(),
        title: id.into(),
        image_path: format!("{id}.jpg").into(),
        thumbnail: slint::Image::from_rgb8(slint::SharedPixelBuffer::new(160, 90)),
        thumbnail_ready: true,
        ..Default::default()
    };
    let library = |ids: &[&str]| {
        ui.set_wallpapers(ModelRc::new(VecModel::from(
            ids.iter().map(|id| photo(id)).collect::<Vec<_>>(),
        )));
    };
    library(&["one", "two", "three"]);
    ui.set_current_wallpaper(photo("one"));
    ui.on_library_index_of(library_index_of);
    let weak = ui.as_weak();
    ui.on_wallpaper_selected(move |item| weak.unwrap().set_selected_wallpaper(item));
    let calls = Rc::new(RefCell::new(Vec::new()));
    let exports = calls.clone();
    ui.on_wallpaper_export_requested(move |id| exports.borrow_mut().push(format!("export:{id}")));
    let favorites = calls.clone();
    ui.on_favorite_toggled(move |id, on| {
        favorites.borrow_mut().push(format!("favorite:{id}:{on}"))
    });
    ui.on_wallpaper_remove_requested(|_| {
        panic!("a context menu must never remove without confirmation")
    });
    window.show()?;
    runtime.set_size(window, INITIAL_SIZE, 1.)?;
    runtime.render(window)?;
    let choose = |key, steps| -> Result<(), Box<dyn Error>> {
        for _ in 0..steps {
            runtime.press_key(window, key)?;
        }
        runtime.press_key(window, Key::Return)?;
        runtime.render(window)?;
        Ok(())
    };

    open_context_menu(runtime, window, "wallpaper-two")?;
    runtime.press_key(window, Key::Escape)?;
    runtime.render(window)?;
    assert_eq!(ui.get_active_wallpaper_id(), "one");
    assert!(calls.borrow().is_empty());

    open_context_menu(runtime, window, "wallpaper-two")?;
    choose(Key::DownArrow, 3)?;
    assert_eq!(ui.get_active_wallpaper_id(), "two");
    assert!(ui.get_show_current_details());
    assert!(runtime.find_by_id(window, "details-source").is_err());
    click(runtime, &ui, "details-close")?;
    ui.set_selected_wallpaper(Default::default());
    runtime.render(window)?;

    open_context_menu(runtime, window, "wallpaper-two")?;
    library(&["three", "one", "two"]);
    runtime.render(window)?;
    choose(Key::UpArrow, 2)?;
    assert_eq!(*calls.borrow(), ["export:two"]);
    assert_eq!(ui.get_active_wallpaper_id(), "one");
    assert_eq!(ui.get_external_action_id(), "two");
    ui.set_external_action_pending(false);
    runtime.render(window)?;

    // Keyboard focus and the preview need not be on the same wallpaper.
    for _ in 0..32 {
        runtime.press_key(window, Key::Tab)?;
        runtime.render(window)?;
        if runtime.find_by_id(window, "wallpaper-focus-three").is_ok() {
            break;
        }
    }
    assert!(
        runtime
            .find_by_id(window, "wallpaper-focus-three")?
            .is_visible()
    );
    runtime.shortcut(window, &[Key::Shift], Key::F10)?;
    runtime.render(window)?;
    choose(Key::DownArrow, 4)?;
    assert_eq!(ui.get_external_action_id(), "three");
    assert_eq!(ui.get_active_wallpaper_id(), "one");
    ui.set_external_action_pending(false);
    runtime.render(window)?;

    click(runtime, &ui, "library-view")?;
    runtime.render(window)?;
    open_context_menu(runtime, window, "wallpaper-three")?;
    choose(Key::DownArrow, 2)?;
    assert_eq!(*calls.borrow(), ["export:two", "favorite:three:true"]);
    assert_eq!(ui.get_active_wallpaper_id(), "one");
    ui.set_favorite_pending_id(Default::default());
    runtime.render(window)?;

    open_context_menu(runtime, window, "wallpaper-three")?;
    library(&["two", "one"]);
    runtime.render(window)?;
    choose(Key::UpArrow, 1)?;
    assert!(ui.get_pending_remove_id().is_empty());
    open_context_menu(runtime, window, "wallpaper-two")?;
    choose(Key::UpArrow, 1)?;
    assert_eq!(ui.get_active_wallpaper_id(), "two");
    assert_eq!(ui.get_pending_remove_id(), "two");
    assert!(
        runtime
            .find_by_id(window, "preview-remove-confirm")?
            .is_visible()
    );
    runtime.press_key(window, Key::Return)?;
    runtime.render(window)?;
    assert!(
        ui.get_pending_remove_id().is_empty(),
        "Enter defaults to cancel"
    );

    runtime.press_key(window, Key::Menu)?;
    runtime.render(window)?;
    choose(Key::DownArrow, 1)?;
    assert!(ui.get_preview_expanded());
    open_context_menu(runtime, window, "preview-image")?;
    choose(Key::UpArrow, 1)?;
    assert_eq!(calls.borrow().last().unwrap(), "export:two");
    assert_eq!(calls.borrow().len(), 3);
    assert!(ui.get_preview_expanded());
    window.hide()?;
    Ok(())
}

fn assert_cold_preview(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::{ModelRc, VecModel, platform::Key};
    let ui = spotlit::MainWindow::new()?;
    let window = ui.window();
    let visible = |id| {
        runtime
            .find_by_id(window, id)
            .is_ok_and(|element| element.is_visible())
    };
    let old = spotlit::WallpaperItem {
        id: "old".into(),
        image_path: "old.jpg".into(),
        ..Default::default()
    };
    ui.set_current_wallpaper(old.clone());
    ui.set_preview_frame(spotlit::PreviewFrame {
        id: old.id.clone(),
        path: old.image_path.clone(),
        image: slint::Image::from_rgb8(slint::SharedPixelBuffer::new(320, 180)),
        ..Default::default()
    });
    ui.set_wallpapers(ModelRc::new(VecModel::from(vec![
        old,
        spotlit::WallpaperItem {
            id: "cold".into(),
            image_path: "cold.jpg".into(),
            preview_path: "small.jpg".into(),
            ..Default::default()
        },
    ])));
    ui.on_library_index_of(library_index_of);
    let weak = ui.as_weak();
    ui.on_wallpaper_selected(move |item| weak.unwrap().set_selected_wallpaper(item));
    window.show()?;
    runtime.set_size(window, (764, 480), 1.)?;
    runtime.render(window)?;
    runtime.double_click(&runtime.find_by_id(window, "wallpaper-cold")?)?;
    runtime.render(window)?;
    assert_eq!(ui.get_active_wallpaper_id(), "cold");
    assert!(
        ui.get_preview_expanded(),
        "double-click must not wait for pixels"
    );
    assert_eq!(ui.get_preview_source(), "cold.jpg");
    assert!(!visible("preview-image"));
    runtime.press_key(window, Key::Escape)?;
    runtime.render(window)?;
    assert!(!ui.get_preview_expanded());
    assert_eq!(ui.get_preview_source(), "small.jpg");
    runtime.press_key(window, ' ')?;
    assert!(ui.get_preview_expanded());
    runtime.render(window)?;
    assert!(!visible("preview-loading"));
    runtime.advance_time(std::time::Duration::from_millis(300))?;
    runtime.render(window)?;
    assert!(visible("preview-loading"));

    let preview = spotlit::PreviewFrame {
        id: "cold".into(),
        path: "small.jpg".into(),
        image: slint::Image::from_rgb8(slint::SharedPixelBuffer::new(960, 540)),
        ..Default::default()
    };
    ui.set_preview_frame(preview.clone());
    runtime.render(window)?;
    assert!(visible("preview-progress"));
    click(runtime, &ui, "viewer-zoom-in")?;
    runtime.render(window)?;
    let bounds = runtime.find_by_id(window, "preview-image")?.bounds();
    ui.set_preview_frame(spotlit::PreviewFrame {
        failed_path: "cold.jpg".into(),
        ..preview
    });
    runtime.render(window)?;
    let retry = runtime.find_by_id(window, "preview-retry")?;
    assert!(visible("viewer-toolbar"));
    assert!(
        retry.bounds().x + retry.bounds().width
            < runtime.find_by_id(window, "viewer-close")?.bounds().x
    );
    assert!(!visible("preview-progress"));
    let idle = || -> Result<(), Box<dyn Error>> {
        runtime.advance_time(std::time::Duration::from_secs(3))?;
        runtime.render(window)?;
        Ok(())
    };
    runtime.move_pointer(window, retry.center())?;
    idle()?;
    assert!(visible("preview-retry"), "never hide a hovered action");
    runtime.move_pointer(window, slint::LogicalPosition::new(300., 200.))?;
    idle()?;
    assert!(!visible("preview-retry") && !visible("viewer-toolbar"));
    runtime.move_pointer(window, slint::LogicalPosition::new(305., 200.))?;
    runtime.render(window)?;
    click(runtime, &ui, "preview-retry")?;
    runtime.render(window)?;
    assert!(ui.get_preview_expanded());
    assert_eq!(
        runtime.find_by_id(window, "preview-image")?.bounds(),
        bounds
    );
    assert!(!visible("preview-retry"));
    assert!(!visible("preview-progress"));
    ui.set_preview_frame(spotlit::PreviewFrame {
        id: "cold".into(),
        path: "cold.jpg".into(),
        image: slint::Image::from_rgb8(slint::SharedPixelBuffer::new(1920, 1080)),
        ..Default::default()
    });
    runtime.advance_time(std::time::Duration::from_millis(300))?;
    runtime.render(window)?;
    assert_eq!(
        runtime.find_by_id(window, "preview-image")?.bounds(),
        bounds
    );
    assert!(!visible("preview-progress"));
    window.hide()?;
    Ok(())
}

fn assert_preview_retry(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    let ui = spotlit::MainWindow::new()?;
    ui.set_current_wallpaper(spotlit::WallpaperItem {
        id: "today".into(),
        image_path: "missing.jpg".into(),
        ..Default::default()
    });
    ui.set_selected_wallpaper(spotlit::WallpaperItem {
        id: "other".into(),
        image_path: "other.jpg".into(),
        thumbnail: slint::Image::from_rgb8(slint::SharedPixelBuffer::new(96, 54)),
        thumbnail_ready: true,
        ..Default::default()
    });
    let requests = std::rc::Rc::new(std::cell::Cell::new(0));
    let received = requests.clone();
    ui.on_preview_load_requested(move || received.set(received.get() + 1));
    ui.window().show()?;
    resize_window(runtime, ui.window(), (764, 480))?;
    for selected in [true, false] {
        if !selected {
            ui.set_selected_wallpaper(Default::default());
        }
        runtime.render(ui.window())?;
        assert!(runtime.find_by_id(ui.window(), "preview-retry").is_err());
        ui.set_preview_frame(spotlit::PreviewFrame {
            id: ui.get_active_wallpaper_id(),
            failed_path: ui.get_preview_source(),
            ..Default::default()
        });
        runtime.render(ui.window())?;
        let before = requests.get();
        let error = runtime.find_by_id(ui.window(), "preview-error")?;
        let retry = runtime.find_by_id(ui.window(), "preview-retry")?;
        assert!(error.is_visible() && retry.is_visible() && retry.is_enabled());
        assert!(error.bounds().x + error.bounds().width <= retry.bounds().x);
        let action = runtime.find_by_id(ui.window(), "preview-apply")?.bounds();
        runtime.click(&retry)?;
        runtime.render(ui.window())?;
        assert!(runtime.find_by_id(ui.window(), "preview-retry").is_err());
        assert_eq!(
            runtime.find_by_id(ui.window(), "preview-apply")?.bounds(),
            action
        );
        assert_eq!(requests.get(), before + 1);
        assert!(ui.get_preview_frame().failed_path.is_empty());
    }
    ui.window().hide()?;
    Ok(())
}

fn assert_lock_screen_guidance(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};
    use spotlit::{LockScreenState, SettingsPage};

    let ui = spotlit::MainWindow::new()?;
    ui.set_current_wallpaper(spotlit::WallpaperItem {
        id: "preview-image".into(),
        caption: "Example".into(),
        image_path: "fixture-preview.png".into(),
        ..Default::default()
    });
    ui.on_wallpaper_sync_requested(|_| panic!("setup must not apply the wallpaper"));
    let action = std::rc::Rc::new(std::cell::Cell::new(None));
    let install = action.clone();
    let enable = action.clone();
    ui.on_gnome_integration_install_requested(move || install.set(Some("install")));
    ui.on_gnome_integration_enabled_changed(move |enabled| {
        assert!(enabled);
        enable.set(Some("enable"));
    });
    ui.window().show()?;
    runtime.set_size(ui.window(), INITIAL_SIZE, 1.0)?;
    for state in [
        LockScreenState::NotInstalled,
        LockScreenState::Disabled,
        LockScreenState::SignOutRequired,
        LockScreenState::Unavailable,
    ] {
        ui.set_settings_page(SettingsPage::Updates);
        ui.set_lock_screen_state(state);
        runtime.render(ui.window())?;
        if state == LockScreenState::Disabled {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: "s".into() });
        } else {
            click(runtime, &ui, "preview-apply")?;
        }
        runtime.render(ui.window())?;
        assert!(ui.get_show_settings(), "expected setup for {state:?}");
        assert_eq!(ui.get_settings_page(), SettingsPage::Wallpaper);
        assert!(!ui.get_sync_pending());
        assert!(!ui.get_settings_save_pending());
        assert_eq!(action.get(), None, "setup must not change the extension");
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Escape.into(),
        });
        assert!(!ui.get_show_settings());
    }

    resize_window(runtime, ui.window(), SNAPSHOT_SIZE)?;
    ui.set_show_settings(true);
    for (state, update, expected) in [
        (LockScreenState::NotInstalled, false, Some("install")),
        (LockScreenState::Disabled, false, Some("enable")),
        (LockScreenState::Disabled, true, Some("install")),
        (LockScreenState::SignOutRequired, true, Some("install")),
        (LockScreenState::SignOutRequired, false, None),
        (LockScreenState::Unavailable, false, None),
    ] {
        ui.set_lock_screen_state(state);
        ui.set_gnome_integration_update_available(update);
        runtime.render(ui.window())?;
        if let Some(action) = expected {
            click(
                runtime,
                &ui,
                if action == "install" {
                    "extension-install"
                } else {
                    "extension-toggle"
                },
            )?;
        } else {
            assert!(
                runtime
                    .find_by_id(ui.window(), "extension-install")
                    .is_err()
            );
            assert!(runtime.find_by_id(ui.window(), "extension-toggle").is_err());
        }
        assert_eq!(action.take(), expected, "{state:?}, update={update}");
        assert_eq!(ui.get_settings_save_pending(), expected.is_some());
        ui.set_settings_save_pending(false);
    }
    ui.window().hide()?;
    Ok(())
}

fn assert_manual_apply_targets_preview(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};

    let ui = spotlit::MainWindow::new()?;
    ui.set_current_wallpaper(spotlit::WallpaperItem {
        id: "preview-image".into(),
        image_path: "fixture-preview.png".into(),
        ..Default::default()
    });
    ui.set_last_applied_id("preview-image".into());
    let applied_ids = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded_ids = std::rc::Rc::clone(&applied_ids);
    ui.on_wallpaper_sync_requested(move |id| recorded_ids.borrow_mut().push(id.to_string()));
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    for modifier in [Key::Control, Key::Meta, Key::Alt, Key::Shift] {
        ui.window().dispatch_event(WindowEvent::KeyPressed {
            text: modifier.into(),
        });
        runtime.press_key(ui.window(), 's')?;
        ui.window().dispatch_event(WindowEvent::KeyReleased {
            text: modifier.into(),
        });
    }
    ui.window()
        .dispatch_event(WindowEvent::KeyPressRepeated { text: "s".into() });
    assert!(applied_ids.borrow().is_empty());
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: "s".into() });
    assert_eq!(*applied_ids.borrow(), ["preview-image"]);
    ui.window().hide()?;
    Ok(())
}

fn assert_removal_confirmation(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};

    let ui = spotlit::MainWindow::new()?;
    let window = ui.window();
    ui.set_current_wallpaper(spotlit::WallpaperItem {
        id: "today".into(),
        title: "Today's wallpaper".into(),
        ..Default::default()
    });
    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let received = calls.clone();
    ui.on_wallpaper_remove_requested(move |id| received.borrow_mut().push(id.to_string()));
    window.show()?;
    resize_window(runtime, window, (764, 480))?;
    runtime.render(window)?;
    window.dispatch_event(WindowEvent::KeyPressed {
        text: Key::Delete.into(),
    });
    runtime.render(window)?;
    window.dispatch_event(WindowEvent::KeyPressRepeated {
        text: Key::Delete.into(),
    });
    window.dispatch_event(WindowEvent::KeyReleased {
        text: Key::Delete.into(),
    });
    runtime.press_key(window, Key::Delete)?;
    assert_eq!(ui.get_pending_remove_id(), "today");
    assert!(calls.borrow().is_empty());
    runtime.press_key(window, Key::Tab)?;
    runtime.press_key(window, Key::Tab)?;
    runtime.press_key(window, Key::Return)?;
    runtime.render(window)?;
    assert!(
        ui.get_pending_remove_id().is_empty(),
        "the default is cancel"
    );
    assert!(calls.borrow().is_empty());

    // A refresh that changes the preview cannot transfer the user's confirmation.
    runtime.press_key(window, Key::Delete)?;
    runtime.render(window)?;
    ui.set_selected_wallpaper(spotlit::WallpaperItem {
        id: "another".into(),
        ..Default::default()
    });
    runtime.render(window)?;
    assert!(ui.get_pending_remove_id().is_empty());
    ui.set_selected_wallpaper(Default::default());
    runtime.render(window)?;
    assert!(calls.borrow().is_empty());

    click(runtime, &ui, "preview-details")?;
    runtime.render(window)?;
    let remove = runtime.find_by_id(window, "preview-remove")?;
    double_click_at(runtime, window, remove.center())?;
    assert!(
        calls.borrow().is_empty(),
        "a double click must not remove a wallpaper"
    );
    runtime.press_key(window, Key::Delete)?;
    runtime.render(window)?;
    let confirm = runtime.find_by_id(window, "preview-remove-confirm")?;
    assert!(confirm.bounds().x + confirm.bounds().width <= remove.bounds().x);
    runtime.click(&confirm)?;
    assert_eq!(*calls.borrow(), ["today"]);
    window.hide()?;
    Ok(())
}

fn assert_history_confirmation(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    let ui = spotlit::MainWindow::new()?;
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let received = calls.clone();
    ui.on_clean_cache_requested(move || received.set(received.get() + 1));
    let items = ["today", "older"].map(|id| spotlit::WallpaperItem {
        id: id.into(),
        ..Default::default()
    });
    ui.set_wallpapers(slint::ModelRc::new(slint::VecModel::from(items.to_vec())));
    ui.set_favorite_wallpapers(slint::ModelRc::new(slint::VecModel::from(vec![
        items[1].clone(),
    ])));
    ui.set_current_wallpaper(spotlit::WallpaperItem {
        id: "today".into(),
        ..Default::default()
    });
    ui.set_show_settings(true);
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "nav-storage")?;
    runtime.render(ui.window())?;
    assert!(
        !runtime
            .find_by_id(ui.window(), "history-clear")?
            .is_enabled(),
        "only the daily photo and a favorite remain"
    );
    ui.set_favorite_wallpapers(Default::default());
    runtime.render(ui.window())?;
    let clear = runtime.find_by_id(ui.window(), "history-clear")?;
    double_click_at(runtime, ui.window(), clear.center())?;
    assert_eq!(
        calls.get(),
        0,
        "double-clicking cleanup must not delete history"
    );
    if ui.get_pending_clean_cache() {
        runtime.press_key(ui.window(), slint::platform::Key::Escape)?;
        runtime.render(ui.window())?;
    }
    click(runtime, &ui, "history-clear")?;
    assert!(ui.get_pending_clean_cache());
    assert_eq!(calls.get(), 0);
    click(runtime, &ui, "nav-app")?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "nav-storage")?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "history-clear")?;
    assert_eq!(
        calls.get(),
        0,
        "switching pages must cancel pending deletion"
    );
    runtime.render(ui.window())?;
    let confirm = runtime.find_by_id(ui.window(), "history-confirm")?;
    assert!(confirm.bounds().x + confirm.bounds().width <= clear.bounds().x);
    runtime.click(&confirm)?;
    assert_eq!(calls.get(), 1);
    ui.window().hide()?;
    Ok(())
}

fn assert_history_limit_confirmation(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};
    let ui = spotlit::MainWindow::new()?;
    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = calls.clone();
    ui.on_history_limit_selected(move |limit, count| recorded.borrow_mut().push((limit, count)));
    ui.set_show_settings(true);
    ui.set_settings_page(spotlit::SettingsPage::Storage);
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "limit-0")?;
    assert_eq!(*calls.borrow(), [(100, 0)]);
    ui.set_settings_save_pending(false);
    let prompt = spotlit::HistoryLimitChange {
        limit: 100,
        count: 37,
    };
    for use_escape in [true, false] {
        ui.set_history_change(prompt.clone());
        runtime.render(ui.window())?;
        if use_escape {
            ui.window().dispatch_event(WindowEvent::KeyPressed {
                text: Key::Escape.into(),
            });
        } else {
            click(runtime, &ui, "limit-cancel")?;
        }
        assert!(ui.get_show_settings());
        assert_eq!(ui.get_history_change().count, 0);
        assert_eq!(calls.borrow().len(), 1);
    }
    ui.set_history_change(prompt);
    runtime.render(ui.window())?;
    click(runtime, &ui, "limit-confirm")?;
    assert_eq!(*calls.borrow(), [(100, 0), (100, 37)]);
    assert!(ui.get_settings_save_pending());
    ui.window().hide()?;
    Ok(())
}

fn assert_archive_requires_confirmation(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use spotlit::ArchivePhase;
    let ui = spotlit::MainWindow::new()?;
    let cancelled = std::rc::Rc::new(std::cell::Cell::new(0));
    let capture = cancelled.clone();
    ui.on_archive_cancelled(move || capture.set(capture.get() + 1));
    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = calls.clone();
    ui.on_archive_requested(move |download| recorded.borrow_mut().push(download));
    ui.set_show_settings(true);
    ui.set_settings_page(spotlit::SettingsPage::Sources);
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    ui.set_history_days(100);
    runtime.render(ui.window())?;
    assert!(calls.borrow().is_empty());
    click(runtime, &ui, "archive-action")?;
    assert_eq!(*calls.borrow(), [false], "first click checks metadata only");
    ui.set_archive_status(spotlit::ArchiveStatus {
        phase: ArchivePhase::Checking,
        ..Default::default()
    });
    runtime.render(ui.window())?;
    click(runtime, &ui, "archive-action")?;
    assert_eq!(cancelled.get(), 1);
    ui.set_archive_status(spotlit::ArchiveStatus {
        phase: ArchivePhase::Ready,
        total: 15,
        ..Default::default()
    });
    runtime.render(ui.window())?;
    click(runtime, &ui, "archive-discard")?;
    assert_eq!(cancelled.get(), 2);
    assert_eq!(*calls.borrow(), [false]);
    click(runtime, &ui, "archive-action")?;
    assert_eq!(
        *calls.borrow(),
        [false, true],
        "second click confirms the download"
    );
    click(runtime, &ui, "settings-close")?;
    ui.set_settings_page(spotlit::SettingsPage::App);
    resize_window(runtime, ui.window(), (764, 480))?;
    runtime.render(ui.window())?;
    let tabs = runtime
        .find_by_id(ui.window(), "filter-favorites")?
        .bounds();
    for phase in [
        ArchivePhase::Checking,
        ArchivePhase::Error,
        ArchivePhase::Running,
        ArchivePhase::Done,
        ArchivePhase::Running,
        ArchivePhase::Stopping,
        ArchivePhase::Stopped,
    ] {
        ui.set_archive_status(spotlit::ArchiveStatus {
            phase,
            total: 15,
            processed: 5,
            added: 4,
            failed: 1,
            ..Default::default()
        });
        runtime.render(ui.window())?;
        let progress = runtime.find_by_id(ui.window(), "archive-progress");
        assert_eq!(
            runtime
                .find_by_id(ui.window(), "filter-favorites")?
                .bounds(),
            tabs
        );
        if matches!(
            phase,
            ArchivePhase::Checking | ArchivePhase::Running | ArchivePhase::Stopping
        ) {
            let progress = progress?;
            assert!(progress.is_visible());
            assert!(progress.bounds().y + progress.bounds().height <= tabs.y);
            assert!(progress.bounds().x + progress.bounds().width < 764.);
            if phase == ArchivePhase::Running {
                runtime.click(&progress)?;
                runtime.render(ui.window())?;
                assert!(ui.get_show_settings());
                assert_eq!(ui.get_settings_page(), spotlit::SettingsPage::Sources);
                assert!(
                    !runtime
                        .find_by_id(ui.window(), "image-quality")?
                        .is_enabled()
                );
                click(runtime, &ui, "nav-storage")?;
                runtime.render(ui.window())?;
                assert!(!runtime.find_by_id(ui.window(), "limit-0")?.is_enabled());
                click(runtime, &ui, "settings-close")?;
            }
        } else {
            assert!(progress.is_err(), "no progress indicator after {phase:?}");
            assert!(
                runtime
                    .find_by_id(ui.window(), "preview-status")?
                    .is_visible()
            );
            let message = ui
                .global::<spotlit::I18n>()
                .invoke_archive_result(ui.get_archive_status());
            assert_eq!(
                message,
                match phase {
                    ArchivePhase::Done => "Added: 4. Failed: 1.",
                    ArchivePhase::Stopped => "Stopped. Added: 4. Failed: 1.",
                    _ => "Could not read the archive. Try again.",
                }
            );
            runtime.advance_time(std::time::Duration::from_secs(5))?;
            runtime.render(ui.window())?;
            assert!(runtime.find_by_id(ui.window(), "preview-status").is_err());
        }
    }
    assert_eq!(*calls.borrow(), [false, true]);
    ui.window().hide()?;
    Ok(())
}

fn assert_update_proxy_controls(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};

    let ui = spotlit::MainWindow::new()?;
    ui.set_show_settings(true);
    ui.set_update_proxy_mode("custom".into());
    ui.set_update_proxy_url("http://127.0.0.1:7890".into());
    let saved = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = saved.clone();
    ui.on_network_proxy_saved(move |mode, url, _| recorded.borrow_mut().push((mode, url)));
    ui.on_update_check_requested(|| panic!("must save edited proxy before checking for updates"));
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;

    for (page, id) in [
        (spotlit::SettingsPage::Sources, "nav-sources"),
        (spotlit::SettingsPage::Storage, "nav-storage"),
        (spotlit::SettingsPage::App, "nav-app"),
        (spotlit::SettingsPage::Wallpaper, "nav-wallpaper"),
        (spotlit::SettingsPage::Updates, "nav-updates"),
    ] {
        click(runtime, &ui, id)?;
        assert_eq!(ui.get_settings_page(), page);
        runtime.render(ui.window())?;
    }
    click(runtime, &ui, "proxy-address")?;
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::End.into(),
    });
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: "/".into() });
    runtime.render(ui.window())?;
    assert!(
        saved.borrow().is_empty(),
        "editing must not persist partial addresses"
    );
    assert!(!ui.get_settings_save_pending());
    let action_count = std::rc::Rc::new(std::cell::Cell::new(0));
    let received = action_count.clone();
    ui.on_update_action_requested(move || received.set(received.get() + 1));
    for (action, expected) in [
        (spotlit::UpdateAction::Check, 0),
        (spotlit::UpdateAction::Download, 0),
        (spotlit::UpdateAction::Install, 1),
        (spotlit::UpdateAction::Restart, 2),
    ] {
        ui.set_update_action_kind(action);
        runtime.render(ui.window())?;
        assert!(
            runtime
                .find_by_id(ui.window(), "proxy-unsaved")?
                .is_visible()
        );
        if expected == 0 {
            assert!(
                !runtime
                    .find_by_id(ui.window(), "update-action")?
                    .is_enabled()
            );
        } else {
            click(runtime, &ui, "update-action")?;
        }
        assert_eq!(
            action_count.get(),
            expected,
            "proxy draft with action {action:?}"
        );
    }
    resize_window(runtime, ui.window(), (820, 620))?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "nav-storage")?;
    assert_eq!(ui.get_settings_page(), spotlit::SettingsPage::Storage);
    runtime.render(ui.window())?;
    click(runtime, &ui, "nav-updates")?;
    assert_eq!(ui.get_settings_page(), spotlit::SettingsPage::Updates);
    runtime.render(ui.window())?;
    click(runtime, &ui, "proxy-save")?;
    assert!(ui.get_settings_save_pending());
    assert_eq!(saved.borrow().len(), 1);
    assert_eq!(saved.borrow()[0].0, "custom");
    assert_eq!(saved.borrow()[0].1, "http://127.0.0.1:7890/");

    ui.set_update_proxy_url("http://127.0.0.1:7890/".into());
    ui.set_settings_save_pending(false);
    resize_window(runtime, ui.window(), SNAPSHOT_SIZE)?;
    runtime.render(ui.window())?;
    assert!(runtime.find_by_id(ui.window(), "proxy-save").is_err());
    assert_eq!(
        saved.borrow().len(),
        1,
        "unchanged settings must not be resaved"
    );
    ui.window().hide()?;
    Ok(())
}

fn assert_proxy_close_confirmation(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::Key;
    use spotlit::SettingsPage;

    let ui = spotlit::MainWindow::new()?;
    ui.set_update_proxy_mode("custom".into());
    ui.set_update_proxy_url("http://localhost:7890".into());
    ui.set_settings_page(SettingsPage::Updates);
    ui.set_show_settings(true);
    let saved = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = saved.clone();
    ui.on_network_proxy_saved(move |_, url, _| recorded.borrow_mut().push(url.to_string()));
    ui.window().show()?;
    runtime.set_size(ui.window(), (804, 480), 1.0)?;
    let edit = || -> Result<(), Box<dyn Error>> {
        runtime.render(ui.window())?;
        click(runtime, &ui, "proxy-address")?;
        runtime.press_key(ui.window(), Key::End)?;
        runtime.type_text(ui.window(), "/")?;
        runtime.render(ui.window())?;
        Ok(())
    };
    edit()?;
    click(runtime, &ui, "nav-app")?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "settings-close")?;
    runtime.render(ui.window())?;
    assert!(ui.get_show_settings());
    assert_eq!(ui.get_settings_page(), SettingsPage::Updates);
    click(runtime, &ui, "proxy-cancel")?;
    runtime.render(ui.window())?;
    assert!(
        runtime
            .find_by_id(ui.window(), "proxy-unsaved")?
            .is_visible()
    );
    runtime.press_key(ui.window(), Key::Escape)?;
    runtime.render(ui.window())?;
    assert!(
        runtime
            .find_by_id(ui.window(), "proxy-cancel")?
            .is_visible(),
        "Escape must reopen the confirmation"
    );
    click(runtime, &ui, "proxy-discard")?;
    assert!(!ui.get_show_settings());
    assert!(saved.borrow().is_empty());

    ui.set_show_settings(true);
    runtime.render(ui.window())?;
    assert!(runtime.find_by_id(ui.window(), "proxy-unsaved").is_err());
    edit()?;
    click(runtime, &ui, "settings-close")?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "proxy-save")?;
    assert!(ui.get_show_settings() && ui.get_settings_save_pending());
    runtime.render(ui.window())?;
    // Simulate an unsuccessful write: no saved state was returned.
    ui.set_settings_save_pending(false);
    runtime.render(ui.window())?;
    assert!(ui.get_show_settings());
    assert!(
        runtime
            .find_by_id(ui.window(), "proxy-unsaved")?
            .is_visible()
    );
    click(runtime, &ui, "proxy-save")?;
    runtime.render(ui.window())?;
    assert_eq!(*saved.borrow(), ["http://localhost:7890/"; 2]);
    ui.set_update_proxy_url(saved.borrow()[1].as_str().into());
    ui.set_settings_save_pending(false);
    runtime.render(ui.window())?;
    assert!(
        !ui.get_show_settings(),
        "close only once the proxy has been saved"
    );
    ui.window().hide()?;
    Ok(())
}

fn assert_settings_layout(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    let ui = spotlit::MainWindow::new()?;
    ui.set_show_settings(true);
    ui.set_change_mode(spotlit::WallpaperPolicy::Library);
    ui.set_lock_screen_state(spotlit::LockScreenState::Ready);
    ui.set_lock_screen_wallpaper_info_enabled(true);
    ui.set_diagnostics_enabled(true);
    ui.window().show()?;
    runtime.set_size(ui.window(), INITIAL_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    let bounds = |id| {
        runtime
            .find_by_id(ui.window(), id)
            .map(|item| item.bounds())
    };
    let dialog = bounds("settings-dialog")?;
    let mut bottom = dialog.y;
    for id in [
        "change-mode",
        "rotation-interval",
        "auto-wallpaper",
        "lock-blur",
        "show-wallpaper-info",
        "caption-language",
        "lock-display",
        "extension-status",
    ] {
        let row = bounds(id)?;
        assert!(row.y >= bottom, "out-of-order control: {id}");
        bottom = row.y + row.height;
    }
    assert!(
        bottom <= dialog.y + dialog.height,
        "extension row must fit at startup"
    );
    ui.set_lock_screen_state(spotlit::LockScreenState::Disabled);
    runtime.render(ui.window())?;
    assert!(bounds("extension-status")?.y < bounds("change-mode")?.y);
    ui.set_lock_screen_state(spotlit::LockScreenState::Native);
    runtime.render(ui.window())?;
    assert!(bounds("extension-status").is_err());
    assert!(bounds("lock-display").is_err());

    click(runtime, &ui, "nav-app")?;
    runtime.render(ui.window())?;
    assert!(bounds("interface-language")?.y < bounds("start-at-login")?.y);
    click(runtime, &ui, "diagnostics-toggle")?;
    runtime.render(ui.window())?;
    assert_eq!(bounds("settings-dialog")?, dialog);
    click(runtime, &ui, "nav-sources")?;
    runtime.render(ui.window())?;
    assert_eq!(bounds("settings-dialog")?, dialog);
    let quality = bounds("image-quality")?;
    ui.set_settings_feedback_text(
        "Settings saved. Sign out of GNOME and sign back in to load the extension.".into(),
    );
    runtime.render(ui.window())?;
    let feedback = bounds("settings-feedback")?;
    let nav = bounds("nav-updates")?;
    assert!(feedback.y >= nav.y + nav.height);
    assert!(feedback.height > 20. && feedback.y + feedback.height < dialog.y + dialog.height);
    assert!(feedback.x + feedback.width <= nav.x + nav.width);
    assert_eq!(bounds("image-quality")?, quality);
    click(runtime, &ui, "nav-updates")?;
    runtime.render(ui.window())?;
    let proxy = bounds("proxy-mode")?;
    assert_eq!((quality.x, quality.width), (proxy.x, proxy.width));
    ui.window().hide()?;
    Ok(())
}

fn resize_window(
    runtime: &SnapshotRuntime,
    window: &slint::Window,
    size: (u32, u32),
) -> Result<(), Box<dyn Error>> {
    runtime.set_size(window, size, 1.0)?;
    window.dispatch_event(slint::platform::WindowEvent::Resized {
        size: slint::LogicalSize::new(size.0 as f32, size.1 as f32),
    });
    Ok(())
}

// The first click replaces the button, but a real double click stays at the same coordinates.
fn double_click_at(
    runtime: &SnapshotRuntime,
    window: &slint::Window,
    position: slint::LogicalPosition,
) -> Result<(), Box<dyn Error>> {
    use slint::platform::{PointerEventButton, WindowEvent};
    let button = PointerEventButton::Left;
    runtime.move_pointer(window, position)?;
    for _ in 0..2 {
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        runtime.render(window)?;
    }
    Ok(())
}

fn click(
    runtime: &SnapshotRuntime,
    ui: &spotlit::MainWindow,
    id: &str,
) -> Result<(), Box<dyn Error>> {
    runtime.click(&runtime.find_by_id(ui.window(), id)?)?;
    Ok(())
}

fn provider_options(proxied: &str) -> slint::ModelRc<spotlit::ProviderOption> {
    slint::ModelRc::new(slint::VecModel::from(
        [
            "bing",
            "commons",
            "nasa_earth",
            "nasa_apod",
            "spotlight",
            "local",
        ]
        .map(|code| spotlit::ProviderOption {
            code: code.into(),
            sync: matches!(code, "bing" | "commons" | "spotlight"),
            rotate: matches!(code, "bing" | "local"),
            proxy: code == proxied,
            status: if code == "commons" {
                spotlit::SourceStatus::Timeout
            } else {
                spotlit::SourceStatus::Idle
            },
        })
        .to_vec(),
    ))
}

fn assert_source_proxy_setup(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::Key;
    use spotlit::SettingsPage;

    let ui = spotlit::MainWindow::new()?;
    ui.set_show_settings(true);
    ui.set_settings_page(SettingsPage::Sources);
    ui.set_provider_options(provider_options(""));
    ui.set_update_proxy_mode("direct".into());
    ui.window().show()?;
    runtime.set_size(ui.window(), (804, 480), 1.0)?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "configure-source-proxy")?;
    runtime.render(ui.window())?;
    runtime.press_key(ui.window(), Key::Escape)?;
    runtime.render(ui.window())?;
    assert!(ui.get_show_settings());
    assert!(runtime.find_by_id(ui.window(), "proxy-address").is_err());

    let toggles = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let capture = toggles.clone();
    ui.on_provider_changed(move |code, setting, enabled| {
        capture.borrow_mut().push((code, setting, enabled));
    });
    let saved = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let capture = saved.clone();
    ui.on_network_proxy_saved(move |mode, url, code| {
        capture.borrow_mut().push((mode, url, code));
    });
    click(runtime, &ui, "proxy-commons")?;
    runtime.render(ui.window())?;
    assert_eq!(ui.get_settings_page(), SettingsPage::Sources);
    assert!(!runtime.find_by_id(ui.window(), "proxy-save")?.is_enabled());
    assert!(toggles.borrow().is_empty());
    let address = "http://localhost:7890";
    runtime.type_text(ui.window(), address)?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "nav-app")?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "settings-close")?;
    runtime.render(ui.window())?;
    assert_eq!(ui.get_settings_page(), SettingsPage::Sources);
    click(runtime, &ui, "proxy-cancel")?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "proxy-save")?;
    runtime.render(ui.window())?;
    assert!(ui.get_settings_save_pending());
    assert_eq!(
        *saved.borrow(),
        [("direct".into(), address.into(), "commons".into())]
    );
    // The worker rejected the address: no source has been changed.
    ui.set_settings_save_pending(false);
    runtime.render(ui.window())?;
    assert!(runtime.find_by_id(ui.window(), "proxy-save")?.is_enabled());
    // Retry with a response fast enough that no frame renders while saving.
    click(runtime, &ui, "proxy-save")?;
    assert_eq!(saved.borrow()[0], saved.borrow()[1]);
    ui.set_update_proxy_url(address.into());
    ui.set_provider_options(provider_options("commons"));
    ui.set_settings_save_pending(false);
    runtime.render(ui.window())?;
    assert!(runtime.find_by_id(ui.window(), "proxy-address").is_err());
    assert!(toggles.borrow().is_empty());
    click(runtime, &ui, "proxy-commons")?;
    assert_eq!(
        *toggles.borrow(),
        [("commons".into(), spotlit::SourceSetting::Proxy, false)]
    );
    ui.set_settings_save_pending(false);
    ui.window().hide()?;
    Ok(())
}

fn assert_provider_controls(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};
    use spotlit::SourceSetting::{Proxy, Rotation, Sync};
    let ui = spotlit::MainWindow::new()?;
    ui.set_show_settings(true);
    ui.set_settings_page(spotlit::SettingsPage::Sources);
    ui.set_provider_options(provider_options("bing"));
    ui.set_update_proxy_url("http://localhost:7890".into());
    let changes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let capture = changes.clone();
    ui.on_provider_changed(move |code, setting, enabled| {
        capture
            .borrow_mut()
            .push((code.to_string(), setting, enabled));
    });
    ui.window().show()?;
    runtime.set_size(ui.window(), INITIAL_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    assert!(runtime.find_by_id(ui.window(), "sync-local").is_err());
    for id in ["proxy-local", "proxy-spotlight"] {
        assert!(runtime.find_by_id(ui.window(), id).is_err());
    }
    for id in [
        "proxy-commons",
        "proxy-bing",
        "proxy-nasa_apod",
        "proxy-nasa_earth",
    ] {
        click(runtime, &ui, id)?;
        assert!(ui.get_settings_save_pending());
        ui.set_settings_save_pending(false);
        runtime.render(ui.window())?;
    }
    assert_eq!(
        *changes.borrow(),
        [
            ("commons".to_owned(), Proxy, true),
            ("bing".to_owned(), Proxy, false),
            ("nasa_apod".to_owned(), Proxy, true),
            ("nasa_earth".to_owned(), Proxy, true),
        ]
    );
    changes.borrow_mut().clear();
    for id in [
        "sync-commons",
        "rotate-commons",
        "rotate-local",
        "sync-nasa_apod",
    ] {
        click(runtime, &ui, id)?;
        assert!(ui.get_settings_save_pending());
        ui.set_settings_save_pending(false);
        runtime.render(ui.window())?;
    }
    assert_eq!(
        *changes.borrow(),
        [
            ("commons".to_owned(), Sync, false),
            ("commons".to_owned(), Rotation, true),
            ("local".to_owned(), Rotation, false),
            ("nasa_apod".to_owned(), Sync, true),
        ]
    );
    assert!(!ui.get_auto_sync_enabled());
    ui.set_daily_options(Default::default());
    ui.set_daily_index(-1);
    ui.set_rotation_available(false);
    for policy in [
        spotlit::WallpaperPolicy::Daily,
        spotlit::WallpaperPolicy::Library,
    ] {
        ui.set_settings_page(spotlit::SettingsPage::Wallpaper);
        ui.set_change_mode(policy);
        runtime.render(ui.window())?;
        assert!(
            !runtime
                .find_by_id(ui.window(), "auto-wallpaper")?
                .is_enabled()
        );
        click(runtime, &ui, "choose-sources")?;
        assert_eq!(ui.get_settings_page(), spotlit::SettingsPage::Sources);
        assert!(!ui.get_settings_save_pending());
    }
    ui.set_daily_index(0);
    ui.set_daily_options(slint::ModelRc::new(slint::VecModel::from(vec![
        "Bing (US)".into(),
        "Wikimedia Commons".into(),
    ])));
    ui.set_change_mode(spotlit::WallpaperPolicy::Daily);
    ui.set_settings_page(spotlit::SettingsPage::Wallpaper);
    let index = std::rc::Rc::new(std::cell::Cell::new(-1));
    let capture = index.clone();
    ui.on_daily_provider_selected(move |i| capture.set(i));
    runtime.render(ui.window())?;
    click(runtime, &ui, "daily-provider")?;
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::DownArrow.into(),
    });
    assert_eq!(index.get(), 1);
    assert!(!ui.get_auto_sync_enabled());
    ui.window().hide()?;
    Ok(())
}

fn assert_image_quality_control(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};
    let ui = spotlit::MainWindow::new()?;
    ui.set_show_settings(true);
    ui.set_settings_page(spotlit::SettingsPage::Sources);
    ui.set_image_quality("full_hd".into());
    let saved = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let received = saved.clone();
    ui.on_image_quality_selected(move |quality| received.borrow_mut().push(quality.to_string()));
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "image-quality")?;
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::DownArrow.into(),
    });
    assert_eq!(*saved.borrow(), ["uhd"]);
    assert!(ui.get_settings_save_pending());
    ui.window().hide()?;
    Ok(())
}

fn assert_auto_wallpaper_requires_a_toggle(
    runtime: &SnapshotRuntime,
) -> Result<(), Box<dyn Error>> {
    let ui = spotlit::MainWindow::new()?;
    let requests = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let received = requests.clone();
    ui.on_auto_sync_changed(move |enabled| received.borrow_mut().push(enabled));
    ui.set_show_settings(true);
    ui.set_lock_screen_state(spotlit::LockScreenState::Disabled);
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    assert!(
        !runtime
            .find_by_id(ui.window(), "auto-wallpaper")?
            .is_enabled()
    );
    assert!(requests.borrow().is_empty());
    ui.set_lock_screen_state(spotlit::LockScreenState::Ready);
    runtime.render(ui.window())?;
    assert!(
        requests.borrow().is_empty(),
        "opening settings must not apply a wallpaper"
    );
    click(runtime, &ui, "auto-wallpaper")?;
    assert_eq!(*requests.borrow(), [true]);
    ui.set_settings_save_pending(false);
    ui.set_auto_sync_enabled(true);
    ui.set_lock_screen_state(spotlit::LockScreenState::Disabled);
    runtime.render(ui.window())?;
    click(runtime, &ui, "auto-wallpaper")?;
    assert_eq!(
        *requests.borrow(),
        [true, false],
        "turning off must remain possible"
    );
    ui.window().hide()?;
    Ok(())
}

fn assert_caption_language_control(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};
    let ui = spotlit::MainWindow::new()?;
    ui.set_show_settings(true);
    ui.set_lock_screen_state(spotlit::LockScreenState::Ready);
    ui.set_lock_screen_wallpaper_info_enabled(true);
    ui.set_caption_language("en".into());
    let saved = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let received = saved.clone();
    ui.on_caption_language_selected(move |language| {
        received.borrow_mut().push(language.to_string())
    });
    ui.on_language_selected(|_| {
        panic!("selecting a caption language must not change the UI language")
    });
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "caption-language")?;
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::DownArrow.into(),
    });
    assert_eq!(*saved.borrow(), ["zh-CN"]);
    assert!(ui.get_settings_save_pending());
    ui.set_settings_save_pending(false);
    ui.set_settings_page(spotlit::SettingsPage::App);
    ui.set_language_code("zh-CN".into());
    let interface = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let received = interface.clone();
    ui.on_language_selected(move |language| received.borrow_mut().push(language.to_string()));
    runtime.render(ui.window())?;
    click(runtime, &ui, "interface-language")?;
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::DownArrow.into(),
    });
    assert_eq!(*interface.borrow(), ["de"]);
    assert_eq!(
        *saved.borrow(),
        ["zh-CN"],
        "interface language must not change captions"
    );
    ui.window().hide()?;
    Ok(())
}

fn assert_wallpaper_information_controls(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use std::{cell::RefCell, rc::Rc};

    let ui = spotlit::MainWindow::new()?;
    ui.set_show_settings(true);
    ui.set_lock_screen_state(spotlit::LockScreenState::Ready);
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    let requests = Rc::new(RefCell::new(Vec::new()));
    let received = requests.clone();
    ui.on_lock_screen_wallpaper_info_changed(move |enabled| received.borrow_mut().push(enabled));
    runtime.render(ui.window())?;
    assert!(!ui.get_lock_screen_wallpaper_info_enabled());
    click(runtime, &ui, "show-wallpaper-info")?;
    assert_eq!(*requests.borrow(), [true]);
    assert!(ui.get_settings_save_pending());
    ui.set_lock_screen_wallpaper_info_enabled(true);
    ui.set_settings_save_pending(false);
    runtime.render(ui.window())?;
    click(runtime, &ui, "show-wallpaper-info")?;
    assert_eq!(*requests.borrow(), [true, false]);
    ui.set_settings_save_pending(false);
    ui.set_gnome_integration_update_available(true);
    runtime.render(ui.window())?;
    assert!(
        !runtime
            .find_by_id(ui.window(), "show-wallpaper-info")?
            .is_enabled()
    );
    assert_eq!(
        requests.borrow().len(),
        2,
        "older extensions must be updated first"
    );
    ui.window().hide()?;
    Ok(())
}

fn render_localized_previews(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    for language in ["de", "zh-CN"] {
        slint::select_bundled_translation(language)?;
        let ui = spotlit::MainWindow::new()?;
        ui.set_show_settings(true);
        ui.set_change_mode(spotlit::WallpaperPolicy::Library);
        ui.set_lock_screen_wallpaper_info_enabled(true);
        ui.set_caption_language("zh-CN".into());
        ui.set_lock_screen_state(spotlit::LockScreenState::Ready);
        ui.set_gnome_integration_update_available(true);
        ui.window().show()?;
        runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
        runtime.advance_time(std::time::Duration::from_millis(300))?;
        runtime.render(ui.window())?.write_png(
            &std::path::Path::new("target/slint-snapshots/settings")
                .join(format!("wallpaper-{language}.png")),
        )?;
        resize_window(runtime, ui.window(), (820, 620))?;
        runtime.render(ui.window())?.write_png(
            &std::path::Path::new("target/slint-snapshots/settings")
                .join(format!("wallpaper-compact-{language}.png")),
        )?;
        ui.set_gnome_integration_update_available(false);
        runtime.render(ui.window())?.write_png(
            &std::path::Path::new("target/slint-snapshots/settings")
                .join(format!("wallpaper-full-{language}.png")),
        )?;
        ui.set_lock_screen_state(spotlit::LockScreenState::NotInstalled);
        runtime.render(ui.window())?.write_png(
            &std::path::Path::new("target/slint-snapshots/settings")
                .join(format!("wallpaper-setup-compact-{language}.png")),
        )?;
        ui.set_settings_page(spotlit::SettingsPage::Sources);
        ui.set_provider_options(provider_options("bing"));
        ui.set_image_quality("uhd".into());
        ui.set_update_proxy_url("http://localhost:7890".into());
        runtime.render(ui.window())?.write_png(
            &std::path::Path::new("target/slint-snapshots/settings")
                .join(format!("sources-compact-{language}.png")),
        )?;
        ui.set_update_proxy_url("".into());
        ui.set_provider_options(provider_options(""));
        runtime.render(ui.window())?;
        click(runtime, &ui, "proxy-commons")?;
        runtime.render(ui.window())?.write_png(
            &std::path::Path::new("target/slint-snapshots/settings")
                .join(format!("sources-setup-{language}.png")),
        )?;
        click(runtime, &ui, "proxy-discard")?;
        ui.set_update_proxy_url("http://localhost:7890".into());
        ui.set_settings_page(spotlit::SettingsPage::Storage);
        ui.set_current_wallpaper(spotlit::WallpaperItem {
            id: "today".into(),
            ..Default::default()
        });
        ui.set_current_is_daily(true);
        let items = (0..13)
            .map(|index| spotlit::WallpaperItem {
                id: if index == 0 {
                    "today".into()
                } else {
                    index.to_string().into()
                },
                ..Default::default()
            })
            .collect::<Vec<_>>();
        ui.set_wallpapers(slint::ModelRc::new(slint::VecModel::from(items)));
        ui.set_pending_clean_cache(true);
        runtime.render(ui.window())?.write_png(
            &std::path::Path::new("target/slint-snapshots/settings")
                .join(format!("storage-compact-{language}.png")),
        )?;
        ui.set_pending_clean_cache(false);
        ui.set_settings_page(spotlit::SettingsPage::Updates);
        ui.set_update_status_kind(spotlit::UpdateStatus::Downloading);
        ui.set_update_action_kind(spotlit::UpdateAction::None);
        assert_eq!(
            ui.get_update_status_text(),
            if language == "de" {
                "Download wird vorbereitet"
            } else {
                "正在准备下载"
            }
        );
        ui.set_update_transfer(spotlit::UpdateTransfer {
            percent: 46,
            amount: "3.9 MiB / 8.5 MiB".into(),
            speed: "672.0 KiB/s".into(),
        });
        runtime.render(ui.window())?.write_png(
            &std::path::Path::new("target/slint-snapshots/settings")
                .join(format!("updates-downloading-compact-{language}.png")),
        )?;
        resize_window(runtime, ui.window(), SNAPSHOT_SIZE)?;
        ui.set_update_proxy_mode("custom".into());
        ui.set_update_proxy_url("http://127.0.0.1:7890".into());
        ui.set_update_status_kind(spotlit::UpdateStatus::Installed);
        ui.set_update_status_version("0.2.0".into());
        ui.set_update_action_kind(spotlit::UpdateAction::Restart);
        runtime.advance_time(std::time::Duration::from_millis(300))?;
        assert_eq!(
            ui.get_update_status_text(),
            if language == "de" {
                "Neustart für v0.2.0"
            } else {
                "重启以使用 v0.2.0"
            }
        );
        runtime.render(ui.window())?.write_png(
            &std::path::Path::new("target/slint-snapshots/settings")
                .join(format!("updates-installed-{language}.png")),
        )?;
        click(runtime, &ui, "proxy-address")?;
        runtime.press_key(ui.window(), slint::platform::Key::End)?;
        runtime.type_text(ui.window(), "/")?;
        click(runtime, &ui, "settings-close")?;
        runtime.render(ui.window())?.write_png(
            &std::path::Path::new("target/slint-snapshots/settings")
                .join(format!("updates-confirm-{language}.png")),
        )?;
        ui.window().hide()?;
    }
    slint::select_bundled_translation("en")?;
    Ok(())
}

fn assert_bundled_translations_preserve_wallpaper_metadata() -> Result<(), Box<dyn Error>> {
    let tray = spotlit::SpotlitTray::new()?;

    slint::select_bundled_translation("zh-CN")?;
    assert_eq!(
        tray.global::<spotlit::I18n>()
            .invoke_message("Ready".into()),
        "就绪"
    );

    let ui = spotlit::MainWindow::new()?;
    ui.set_current_wallpaper(spotlit::WallpaperItem {
        id: "test".into(),
        title: "Lake Tahoe at Sunrise".into(),
        ..Default::default()
    });
    let strings = ui.global::<spotlit::I18n>();
    assert_eq!(strings.invoke_wallpaper_count(1), "1 张壁纸");
    assert_eq!(strings.invoke_favorite_count(0), "0 个收藏");

    assert_eq!(
        ui.global::<spotlit::I18n>().invoke_message("Ready".into()),
        "就绪"
    );
    ui.set_update_status_kind(spotlit::UpdateStatus::Installed);
    ui.set_update_status_version("0.2.0".into());
    assert_eq!(ui.get_update_status_text(), "重启以使用 v0.2.0");
    assert_eq!(
        ui.global::<spotlit::I18n>()
            .invoke_message("Network proxy saved".into()),
        "网络代理已保存"
    );
    assert_eq!(
        ui.global::<spotlit::I18n>()
            .invoke_message("Invalid HTTP proxy address".into()),
        "HTTP 代理地址无效"
    );
    assert_eq!(
        ui.global::<spotlit::I18n>()
            .invoke_message("Update installation cancelled".into()),
        "更新安装已取消"
    );
    assert_eq!(ui.get_current_wallpaper().title, "Lake Tahoe at Sunrise");
    assert_eq!(
        ui.global::<spotlit::I18n>()
            .invoke_message("Wallpaper information setting saved".into()),
        "壁纸信息显示设置已保存"
    );
    assert_eq!(
        ui.global::<spotlit::I18n>()
            .invoke_message("Lock screen display saved".into()),
        "锁屏显示设置已保存"
    );
    for (message, translated) in [
        (
            "GNOME extension updated without signing out",
            "GNOME 扩展已更新，无需注销",
        ),
        ("GNOME extension update pending", "GNOME 扩展更新等待生效"),
        (
            "GNOME extension update requires signing out",
            "GNOME 扩展更新需要注销后重新登录",
        ),
        (
            "platform operation failed: GNOME extension update failed; previous version restored",
            "GNOME 扩展更新失败，已恢复原版本",
        ),
    ] {
        assert_eq!(
            ui.global::<spotlit::I18n>().invoke_message(message.into()),
            translated
        );
    }

    slint::select_bundled_translation("de")?;
    assert_eq!(strings.invoke_wallpaper_count(1), "1 Bild");
    assert_eq!(strings.invoke_wallpaper_count(2), "2 Bilder");
    assert_eq!(strings.invoke_favorite_count(1), "1 Favorit");
    assert_eq!(
        ui.global::<spotlit::I18n>().invoke_message("Ready".into()),
        "Bereit"
    );
    assert_eq!(ui.get_update_status_text(), "Neustart für v0.2.0");
    assert_eq!(ui.get_current_wallpaper().title, "Lake Tahoe at Sunrise");
    assert_eq!(
        ui.global::<spotlit::I18n>()
            .invoke_message("Wallpaper information setting saved".into()),
        "Anzeige der Bildinformationen gespeichert"
    );
    assert_eq!(
        ui.global::<spotlit::I18n>()
            .invoke_message("Lock screen display saved".into()),
        "Sperrbildschirm-Anzeige gespeichert"
    );
    assert_eq!(
        ui.global::<spotlit::I18n>()
            .invoke_message("GNOME extension updated without signing out".into()),
        "GNOME-Erweiterung ohne Abmeldung aktualisiert"
    );

    slint::select_bundled_translation("en")?;
    assert_eq!(strings.invoke_wallpaper_count(1), "1 wallpaper");
    assert_eq!(strings.invoke_favorite_count(2), "2 favorites");
    Ok(())
}

fn check_snapshot(
    runtime: &SnapshotRuntime,
    ui: &SnapshotHarness,
    name: &str,
    expected_size: (u32, u32),
    mode: SnapshotMode,
    store: &SnapshotStore,
) -> Result<(), Box<dyn Error>> {
    runtime.advance_time(std::time::Duration::from_millis(300))?;
    let frame = runtime.render(ui.window())?;
    assert_eq!(frame.dimensions(), expected_size);

    SnapshotAssertion::try_new(name, frame)?
        .store(store.clone())
        .policy(ComparisonPolicy::Exact)
        .mode(mode)
        .check()?;
    Ok(())
}
