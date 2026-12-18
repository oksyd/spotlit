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
    import { DisplayPolicy, LockScreenState, SettingsPage, UpdateAction, UpdateStatus, WallpaperPolicy } from "../src/ui/models.slint";
    import { MainWindow } from "../src/ui/app-window.slint";

    export component SnapshotHarness inherits MainWindow {
        default-font-family: "Tuffy";
        has-current: true;
        current-id: "bing-us-2026-08-07";
        current-title: "Lake Tahoe at Sunrise";
        current-caption: "Sierra Nevada, California, United States";
        current-details: "3840 x 2160 | 2026-08-07 14:30";
        current-preview-source-path: "fixture-wallpaper.jpg";
        wallpapers: [
            { id: root.current-id, title: root.current-title, caption: root.current-caption, details: root.current-details, list-subtitle: "3840×2160 · 2026-08-07" },
            { id: "pacific-coast", title: "Pacific Coast", details: "1920 x 1080 | 2026-08-06 10:00", list-subtitle: "1920×1080 · 2026-08-06", favorite: true },
        ];
        favorite-wallpapers: [root.wallpapers[1]];
        library-summary: "2 wallpapers";
        favorite-summary: "1 favorite";
        lock-screen-state: root.snapshot-spotlight ? LockScreenState.native : root.snapshot-lock-state;
        current-is-daily: true;
        daily-bing-available: !root.snapshot-spotlight;
        wallpaper-source: root.snapshot-policy;
        gnome-integration-update-available: root.snapshot-extension-update;
        last-applied-id: root.snapshot-applied ? root.current-id : "";
        last-applied-time: root.snapshot-applied ? "2026-08-07 14:30" : "";
        lock-screen-display: DisplayPolicy.plugged-in;
        update-status-text: root.snapshot-update-status;
        update-status-kind: root.snapshot-downloading ? UpdateStatus.downloading : UpdateStatus.not-checked;
        update-transfer: { percent: 46, amount: "3.9 MiB / 8.5 MiB", speed: "672.0 KiB/s" };
        update-action-kind: root.snapshot-update-action;
        update-proxy-mode: root.snapshot-proxy-mode;
        update-proxy-url: root.snapshot-proxy-url;

        history-change: { limit: 100, count: root.snapshot-removals };
        in-out property <int> snapshot-removals: 0;
        in-out property <bool> snapshot-show-settings: false;
        in-out property <SettingsPage> snapshot-settings-page: SettingsPage.wallpaper;
        in-out property <LockScreenState> snapshot-lock-state: LockScreenState.ready;
        in-out property <bool> snapshot-dark-theme: false;
        in-out property <WallpaperPolicy> snapshot-policy: WallpaperPolicy.daily-bing;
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
    assert_lock_screen_guidance(&runtime)?;
    assert_proxy_close_confirmation(&runtime)?;
    assert_settings_layout(&runtime)?;
    assert_manual_apply_targets_preview(&runtime)?;
    assert_preview_fits_image(&runtime)?;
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
            ui.set_snapshot_policy(WallpaperPolicy::DailyBing);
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
    ui.set_snapshot_policy(WallpaperPolicy::DailyBing);

    ui.set_snapshot_settings_page(SettingsPage::Storage);
    ui.set_snapshot_dark_theme(true);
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
    assert_bing_quality_control(&runtime)?;
    assert_caption_language_control(&runtime)?;
    assert_wallpaper_information_controls(&runtime)?;
    assert_auto_wallpaper_requires_a_toggle(&runtime)?;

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
    let browse_first = ui.get_library_viewport().first;
    let query_seen = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let received = query_seen.clone();
    ui.on_filter_library(move |_, q| {
        received.replace(q.to_string());
        Default::default()
    });
    ui.on_sync_requested(|| panic!("typing in search must not apply a wallpaper"));
    ui.on_favorite_toggled(|_, _| panic!("typing in search must not favorite a wallpaper"));
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: "f".into() });
    ui.window().dispatch_event(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    assert!(ui.get_search_open());
    for ch in ["d", "f", "s"] {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: ch.into() });
    }
    runtime.render(ui.window())?;
    assert_eq!(ui.get_library_items().row_count(), 0);
    assert_eq!(query_seen.borrow().as_str(), "dfs");
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Escape.into(),
    });
    runtime.render(ui.window())?;
    assert!(!ui.get_search_open());
    assert_eq!(ui.get_library_viewport().first, browse_first);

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
    ui.set_current_caption("Photo description and original credit".into());
    ui.set_has_current(true);
    ui.set_current_id("test-preview".into());
    ui.set_current_title("Preview".into());
    ui.set_current_preview(marked_image(320, 180));
    ui.set_current_preview_ready(true);
    let applied = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let received = applied.clone();
    ui.on_wallpaper_sync_requested(move |id| *received.borrow_mut() = id.to_string());
    ui.window().show()?;

    // Expected full-photo bounds in logical pixels, independent of the Slint bindings.
    for (size, selected, bounds, details) in [
        (INITIAL_SIZE, None, (14, 14, 796, 448), false),
        ((1400, 560), Some((240, 180)), (259, 14, 499, 374), false),
        ((900, 650), Some((180, 320)), (158, 14, 261, 464), false),
        ((804, 480), Some((480, 160)), (14, 14, 460, 153), true),
        ((2560, 1440), None, (14, 14, 2114, 1189), false),
    ] {
        resize_window(runtime, ui.window(), size)?;
        if let Some((w, h)) = selected {
            ui.set_selected_wallpaper(spotlit::WallpaperItem {
                id: "selected-preview".into(),
                title: "Another wallpaper".into(),
                caption: if details { "" } else { "Original photo credit" }.into(),
                ..Default::default()
            });
            ui.set_selected_preview(marked_image(w, h));
            ui.set_selected_preview_ready(true);
        }
        ui.set_has_selection(selected.is_some());
        ui.set_show_current_details(false);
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
        if size == INITIAL_SIZE || details {
            let photo = runtime.find_by_id(ui.window(), "preview-image")?.bounds();
            click(runtime, &ui, "preview-more")?;
            assert!(ui.get_show_current_details());
            ui.set_action_feedback_text("Status".into());
            runtime.render(ui.window())?;
            assert_eq!(
                photo,
                runtime.find_by_id(ui.window(), "preview-image")?.bounds()
            );
            let menu = runtime.find_by_id(ui.window(), "preview-actions")?.bounds();
            let title = runtime.find_by_id(ui.window(), "preview-title")?.bounds();
            assert!(menu.y + menu.height <= title.y || menu.y >= title.y + title.height);
            assert!(menu.y >= 0. && menu.y + menu.height <= size.1 as f32);
            click(runtime, &ui, "preview-remove")?;
            assert!(!ui.get_pending_remove_id().is_empty());
            runtime.press_key(ui.window(), slint::platform::Key::Escape)?;
            assert!(!ui.get_show_current_details());
            assert!(ui.get_pending_remove_id().is_empty());
            ui.set_action_feedback_text("".into());
        }
        if size == (804, 480) {
            click(runtime, &ui, "preview-apply")?;
            assert_eq!(&*applied.borrow(), "selected-preview");
        }
    }

    resize_window(runtime, ui.window(), INITIAL_SIZE)?;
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
        ui.set_has_current(true);
        ui.set_current_preview_ready(true);
        ui.set_current_id("photo".into());
        ui.window().show()?;
        let photo = slint::Image::load_from_path(path)?;
        let date = jiff::tz::TimeZone::system()
            .to_datetime(jiff::Timestamp::try_from(path.metadata()?.modified()?)?)
            .date();
        let item = spotlit::WallpaperItem {
            id: ui.get_current_id(),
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
        ui.set_current_title(item.title.clone());
        ui.set_current_details(item.details.clone());
        ui.set_current_image_path(path.to_string_lossy().as_ref().into());
        ui.set_current_preview(photo);
        ui.set_wallpapers(slint::ModelRc::new(slint::VecModel::from(vec![item])));
        let output = std::path::Path::new("target/slint-snapshots/main");
        std::fs::create_dir_all(output)?;
        for (name, size, language, dark) in [
            ("wallpaper-preview", INITIAL_SIZE, "en", false),
            ("wallpaper-compact", (804, 480), "de", true),
        ] {
            slint::select_bundled_translation(language)?;
            ui.set_library_summary(ui.global::<spotlit::I18n>().invoke_wallpaper_count(1));
            ui.set_dark_theme(dark);
            resize_window(runtime, ui.window(), size)?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}.png")))?;
            click(runtime, &ui, "preview-more")?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}-actions.png")))?;
            runtime.press_key(ui.window(), slint::platform::Key::Escape)?;
        }
        slint::select_bundled_translation("en")?;
        ui.window().hide()?;
    }
    Ok(())
}

fn assert_lock_screen_guidance(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};
    use spotlit::{LockScreenState, SettingsPage};

    let ui = spotlit::MainWindow::new()?;
    ui.set_has_current(true);
    ui.set_current_id("preview-image".into());
    ui.set_current_caption("Example".into());
    ui.set_current_image_path("fixture-preview.png".into());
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
    let ui = spotlit::MainWindow::new()?;
    ui.set_has_current(true);
    ui.set_current_id("preview-image".into());
    ui.set_current_image_path("fixture-preview.png".into());
    ui.set_last_applied_id("preview-image".into());
    let applied_ids = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded_ids = std::rc::Rc::clone(&applied_ids);
    ui.on_wallpaper_sync_requested(move |id| recorded_ids.borrow_mut().push(id.to_string()));
    ui.on_sync_requested(|| panic!("manual apply must not resolve a different desktop image"));
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: "s".into() });
    assert_eq!(*applied_ids.borrow(), ["preview-image"]);
    ui.window().hide()?;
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
    ui.set_has_current(true);
    ui.set_current_id("today".into());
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
    click(runtime, &ui, "history-clear")?;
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
    let ui = spotlit::MainWindow::new()?;
    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = calls.clone();
    ui.on_archive_requested(move |download| recorded.borrow_mut().push(download));
    ui.set_show_settings(true);
    ui.set_settings_page(spotlit::SettingsPage::Storage);
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    ui.set_bing_history_days(100);
    runtime.render(ui.window())?;
    assert!(calls.borrow().is_empty());
    click(runtime, &ui, "archive-action")?;
    assert_eq!(*calls.borrow(), [false], "first click checks metadata only");
    ui.set_archive_status(spotlit::ArchiveStatus {
        phase: "ready".into(),
        total: 15,
        ..Default::default()
    });
    runtime.render(ui.window())?;
    click(runtime, &ui, "archive-action")?;
    assert_eq!(
        *calls.borrow(),
        [false, true],
        "second click confirms the download"
    );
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
    ui.on_update_proxy_saved(move |mode, url| recorded.borrow_mut().push((mode, url)));
    ui.on_update_check_requested(|| panic!("must save edited proxy before checking for updates"));
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;

    for (page, id) in [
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
    ui.on_update_proxy_saved(move |_, url| recorded.borrow_mut().push(url.to_string()));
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
    ui.set_wallpaper_source(spotlit::WallpaperPolicy::Library);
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
        "wallpaper-source",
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
    assert!(bounds("extension-status")?.y < bounds("wallpaper-source")?.y);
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
    click(runtime, &ui, "nav-storage")?;
    runtime.render(ui.window())?;
    assert_eq!(bounds("settings-dialog")?, dialog);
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

fn click(
    runtime: &SnapshotRuntime,
    ui: &spotlit::MainWindow,
    id: &str,
) -> Result<(), Box<dyn Error>> {
    runtime.click(&runtime.find_by_id(ui.window(), id)?)?;
    Ok(())
}

fn assert_bing_quality_control(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};
    let ui = spotlit::MainWindow::new()?;
    ui.set_show_settings(true);
    ui.set_daily_bing_available(true);
    ui.set_settings_page(spotlit::SettingsPage::Storage);
    ui.set_bing_quality("full_hd".into());
    let saved = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let received = saved.clone();
    ui.on_bing_quality_selected(move |quality| received.borrow_mut().push(quality.to_string()));
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    click(runtime, &ui, "bing-quality")?;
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
    ui.set_daily_bing_available(true);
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
    ui.set_daily_bing_available(true);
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
        ui.set_daily_bing_available(true);
        ui.set_wallpaper_source(spotlit::WallpaperPolicy::Library);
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
        ui.set_settings_page(spotlit::SettingsPage::Storage);
        ui.set_has_current(true);
        ui.set_current_id("today".into());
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
    ui.set_current_title("Lake Tahoe at Sunrise".into());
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
            .invoke_message("Update proxy saved".into()),
        "更新代理已保存"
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
    assert_eq!(ui.get_current_title(), "Lake Tahoe at Sunrise");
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
    assert_eq!(strings.invoke_wallpaper_count(1), "1 Hintergrundbild");
    assert_eq!(strings.invoke_wallpaper_count(2), "2 Hintergrundbilder");
    assert_eq!(strings.invoke_favorite_count(1), "1 Favorit");
    assert_eq!(
        ui.global::<spotlit::I18n>().invoke_message("Ready".into()),
        "Bereit"
    );
    assert_eq!(ui.get_update_status_text(), "Neustart für v0.2.0");
    assert_eq!(ui.get_current_title(), "Lake Tahoe at Sunrise");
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
