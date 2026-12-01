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
            { id: root.current-id, title: root.current-title, caption: root.current-caption, details: root.current-details },
            { id: "pacific-coast", title: "Pacific Coast", details: "California, United States", favorite: true },
        ];
        library-summary: "2 wallpapers";
        favorite-summary: "1 favorite";
        gnome-integration-visible: !root.snapshot-spotlight;
        daily-bing-available: !root.snapshot-spotlight;
        wallpaper-source-text: root.snapshot-policy;
        gnome-integration-update-available: root.snapshot-extension-update;
        last-applied-id: root.snapshot-applied ? root.current-id : "";
        last-applied-time: root.snapshot-applied ? "2026-08-07 14:30" : "";
        gnome-integration-state-text: "Ready";
        lock-screen-display-text: "Plugged In";
        lock-screen-apply-available: true;
        update-status-text: root.snapshot-update-status;
        update-action-kind: root.snapshot-update-action;
        update-proxy-mode: root.snapshot-proxy-mode;
        update-proxy-url: root.snapshot-proxy-url;

        in-out property <bool> snapshot-show-settings: false;
        in-out property <string> snapshot-settings-page: "wallpaper";
        in-out property <bool> snapshot-dark-theme: false;
        in-out property <string> snapshot-policy: "Daily Bing";
        in-out property <bool> snapshot-extension-update: false;
        in-out property <bool> snapshot-spotlight: false;
        in-out property <bool> snapshot-applied: false;
        in-out property <length> snapshot-width: 1180px;
        in-out property <length> snapshot-height: 680px;
        in-out property <string> snapshot-update-status: "Up to date (v0.1.0)";
        in-out property <string> snapshot-update-action: "check";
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

#[test]
fn main_window_visual_snapshots() -> Result<(), Box<dyn Error>> {
    let runtime = SnapshotRuntime::builder()
        .clock_mode(ClockMode::Manual)
        .build()?;
    assert_bundled_translations_preserve_wallpaper_metadata()?;
    assert_manual_apply_targets_preview(&runtime)?;
    assert_preview_fits_image(&runtime)?;

    let ui = SnapshotHarness::new()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;

    let mode = SnapshotMode::from_env()?.unwrap_or(SnapshotMode::Verify);
    let store = SnapshotStore::new("tests/snapshots", "target/slint-snapshots");

    check_snapshot(
        &runtime,
        &ui,
        "main/default-light",
        SNAPSHOT_SIZE,
        mode,
        &store,
    )?;

    ui.set_snapshot_show_settings(true);
    for page in ["wallpaper", "storage", "app", "updates"] {
        ui.set_snapshot_settings_page(page.into());
        check_snapshot(
            &runtime,
            &ui,
            &format!("settings/{page}-light"),
            SNAPSHOT_SIZE,
            mode,
            &store,
        )?;

        if page == "updates" {
            ui.set_snapshot_update_status("Version v0.2.0 available".into());
            ui.set_snapshot_update_action("download".into());
            check_snapshot(
                &runtime,
                &ui,
                "settings/updates-available-light",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_update_status("Ready to install v0.2.0".into());
            ui.set_snapshot_update_action("install".into());
            check_snapshot(
                &runtime,
                &ui,
                "settings/updates-ready-light",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_update_status("Restart to use v0.2.0".into());
            ui.set_snapshot_update_action("restart".into());
            check_snapshot(
                &runtime,
                &ui,
                "settings/updates-installed-light",
                SNAPSHOT_SIZE,
                mode,
                &store,
            )?;
            ui.set_snapshot_update_status("Up to date (v0.1.0)".into());
            ui.set_snapshot_update_action("check".into());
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
            ui.set_snapshot_policy("Library".into());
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
            ui.set_snapshot_policy("Daily Bing".into());
        }
    }

    ui.set_snapshot_settings_page("wallpaper".into());
    ui.set_snapshot_policy("Current Desktop".into());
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
    ui.set_snapshot_policy("Daily Bing".into());

    ui.set_snapshot_settings_page("storage".into());
    ui.set_snapshot_dark_theme(true);
    check_snapshot(
        &runtime,
        &ui,
        "settings/storage-dark",
        SNAPSHOT_SIZE,
        mode,
        &store,
    )?;

    ui.set_snapshot_settings_page("wallpaper".into());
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
    ui.set_snapshot_policy("Library".into());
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
    ui.set_snapshot_settings_page("updates".into());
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
    ui.set_snapshot_width(1180.0);
    ui.set_snapshot_height(680.0);
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    ui.set_snapshot_show_settings(false);
    ui.set_snapshot_applied(true);
    check_snapshot(
        &runtime,
        &ui,
        "main/applied-light",
        SNAPSHOT_SIZE,
        mode,
        &store,
    )?;

    assert_history_confirmation(&runtime)?;
    assert_update_proxy_controls(&runtime)?;
    assert_bing_quality_control(&runtime)?;
    assert_caption_language_control(&runtime)?;
    assert_wallpaper_information_controls(&runtime)?;
    assert_auto_wallpaper_requires_a_toggle(&runtime)?;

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
        (SNAPSHOT_SIZE, None, (14, 14, 796, 448), false),
        ((1400, 560), Some((240, 180)), (273, 14, 499, 374), false),
        ((900, 650), Some((180, 320)), (142, 14, 261, 464), false),
        ((804, 480), Some((480, 160)), (14, 14, 420, 140), true),
        ((2560, 1440), None, (14, 14, 2176, 1224), false),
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
        ui.set_show_current_details(details);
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
        if size == SNAPSHOT_SIZE {
            click(ui.window(), (x + w - 260) as f32, (y + h + 12 + 20) as f32);
            assert!(
                ui.get_show_current_details(),
                "the details button follows the photo"
            );
        }
        if size == (804, 480) {
            click(ui.window(), (x + 68) as f32, (y + h + 12 + 40 + 20) as f32);
            assert!(
                !ui.get_show_current_details(),
                "compact toolbar closes details"
            );
            runtime.render(ui.window())?;
            click(ui.window(), (x + 240) as f32, (y + h + 12 + 40 + 20) as f32);
            assert_eq!(&*applied.borrow(), "selected-preview");
        }
    }

    ui.window().hide()?;
    if let Some(path) = std::env::var_os("SPOTLIT_TEST_WALLPAPER") {
        let path = std::path::Path::new(&path);
        let ui = spotlit::MainWindow::new()?;
        ui.set_has_current(true);
        ui.set_current_preview_ready(true);
        ui.set_current_id("photo".into());
        ui.window().show()?;
        let photo = slint::Image::load_from_path(path)?;
        let item = spotlit::WallpaperItem {
            id: ui.get_current_id(),
            title: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref()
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
            ("wallpaper-preview", SNAPSHOT_SIZE, "en", false),
            ("wallpaper-compact", (804, 480), "de", true),
        ] {
            slint::select_bundled_translation(language)?;
            ui.set_library_summary(ui.global::<spotlit::I18n>().invoke_wallpaper_count(1));
            ui.set_dark_theme(dark);
            resize_window(runtime, ui.window(), size)?;
            runtime
                .render(ui.window())?
                .write_png(&output.join(format!("{name}.png")))?;
        }
        slint::select_bundled_translation("en")?;
        ui.window().hide()?;
    }
    Ok(())
}

fn assert_manual_apply_targets_preview(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    let ui = spotlit::MainWindow::new()?;
    ui.set_has_current(true);
    ui.set_current_id("preview-image".into());
    ui.set_current_image_path("fixture-preview.png".into());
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
    ui.set_show_settings(true);
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    click(ui.window(), 310.0, 187.0);
    runtime.render(ui.window())?;
    click(ui.window(), 844.0, 247.0);
    assert_eq!(calls.get(), 0);
    click(ui.window(), 310.0, 224.0);
    runtime.render(ui.window())?;
    click(ui.window(), 310.0, 187.0);
    runtime.render(ui.window())?;
    click(ui.window(), 844.0, 247.0);
    assert_eq!(
        calls.get(),
        0,
        "switching pages must cancel pending deletion"
    );
    click(ui.window(), 844.0, 247.0);
    assert_eq!(calls.get(), 1);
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

    for (page, y) in [
        ("storage", 187.0),
        ("app", 224.0),
        ("wallpaper", 150.0),
        ("updates", 261.0),
    ] {
        click(ui.window(), 310.0, y);
        assert_eq!(ui.get_settings_page().as_str(), page);
        runtime.render(ui.window())?;
    }
    // Coordinates follow the updates-proxy visual baseline.
    click(ui.window(), 700.0, 360.0);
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
        ("check", 0),
        ("download", 0),
        ("install", 1),
        ("restart", 2),
    ] {
        ui.set_update_action_kind(action.into());
        runtime.render(ui.window())?;
        click(ui.window(), 880.0, 250.0);
        assert_eq!(
            action_count.get(),
            expected,
            "proxy draft with action {action}"
        );
    }
    resize_window(runtime, ui.window(), (820, 620))?;
    runtime.render(ui.window())?;
    click(ui.window(), 110.0, 157.0);
    assert_eq!(ui.get_settings_page().as_str(), "storage");
    runtime.render(ui.window())?;
    click(ui.window(), 110.0, 231.0);
    assert_eq!(ui.get_settings_page().as_str(), "updates");
    runtime.render(ui.window())?;
    click(ui.window(), 708.0, 330.0);
    assert!(ui.get_settings_save_pending());
    assert_eq!(saved.borrow().len(), 1);
    assert_eq!(saved.borrow()[0].0, "custom");
    assert_eq!(saved.borrow()[0].1, "http://127.0.0.1:7890/");

    ui.set_update_proxy_url("http://127.0.0.1:7890/".into());
    ui.set_settings_save_pending(false);
    resize_window(runtime, ui.window(), SNAPSHOT_SIZE)?;
    runtime.render(ui.window())?;
    click(ui.window(), 888.0, 360.0);
    assert_eq!(
        saved.borrow().len(),
        1,
        "unchanged settings must not be resaved"
    );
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

fn click(window: &slint::Window, x: f32, y: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};

    let position = slint::LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
}

fn assert_bing_quality_control(runtime: &SnapshotRuntime) -> Result<(), Box<dyn Error>> {
    use slint::platform::{Key, WindowEvent};
    let ui = spotlit::MainWindow::new()?;
    ui.set_show_settings(true);
    ui.set_daily_bing_available(true);
    ui.set_wallpaper_source_text("Library".into());
    ui.set_gnome_integration_visible(true);
    ui.set_bing_quality("full_hd".into());
    let saved = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let received = saved.clone();
    ui.on_bing_quality_selected(move |quality| received.borrow_mut().push(quality.to_string()));
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    click(ui.window(), 913.0, 566.0);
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
    ui.set_lock_screen_apply_available(false);
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    runtime.render(ui.window())?;
    click(ui.window(), 904.0, 255.0);
    assert!(requests.borrow().is_empty());
    ui.set_lock_screen_apply_available(true);
    runtime.render(ui.window())?;
    assert!(
        requests.borrow().is_empty(),
        "opening settings must not apply a wallpaper"
    );
    click(ui.window(), 904.0, 255.0);
    assert_eq!(*requests.borrow(), [true]);
    ui.set_settings_save_pending(false);
    ui.set_auto_sync_enabled(true);
    ui.set_lock_screen_apply_available(false);
    runtime.render(ui.window())?;
    click(ui.window(), 904.0, 255.0);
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
    ui.set_gnome_integration_visible(true);
    ui.set_gnome_integration_state_text("Ready".into());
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
    click(ui.window(), 918.0, 456.0);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::DownArrow.into(),
    });
    assert_eq!(*saved.borrow(), ["zh-CN"]);
    assert!(ui.get_settings_save_pending());
    ui.set_settings_save_pending(false);
    ui.set_settings_page("app".into());
    ui.set_language_code("zh-CN".into());
    let interface = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let received = interface.clone();
    ui.on_language_selected(move |language| received.borrow_mut().push(language.to_string()));
    runtime.render(ui.window())?;
    click(ui.window(), 918.0, 362.0);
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
    ui.set_gnome_integration_visible(true);
    ui.set_gnome_integration_state_text("Ready".into());
    ui.window().show()?;
    runtime.set_size(ui.window(), SNAPSHOT_SIZE, 1.0)?;
    let requests = Rc::new(RefCell::new(Vec::new()));
    let received = requests.clone();
    ui.on_lock_screen_wallpaper_info_changed(move |enabled| received.borrow_mut().push(enabled));
    runtime.render(ui.window())?;
    assert!(!ui.get_lock_screen_wallpaper_info_enabled());
    click(ui.window(), 904.0, 414.0);
    assert_eq!(*requests.borrow(), [true]);
    assert!(ui.get_settings_save_pending());
    ui.set_lock_screen_wallpaper_info_enabled(true);
    ui.set_settings_save_pending(false);
    runtime.render(ui.window())?;
    click(ui.window(), 904.0, 414.0);
    assert_eq!(*requests.borrow(), [true, false]);
    ui.set_settings_save_pending(false);
    ui.set_gnome_integration_update_available(true);
    runtime.render(ui.window())?;
    click(ui.window(), 904.0, 414.0);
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
        ui.set_wallpaper_source_text("Library".into());
        ui.set_lock_screen_wallpaper_info_enabled(true);
        ui.set_caption_language("zh-CN".into());
        ui.set_gnome_integration_visible(true);
        ui.set_gnome_integration_state_text("Ready".into());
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
        resize_window(runtime, ui.window(), SNAPSHOT_SIZE)?;
        ui.set_settings_page("updates".into());
        ui.set_update_proxy_mode("custom".into());
        ui.set_update_proxy_url("http://127.0.0.1:7890".into());
        ui.set_update_status_kind("installed".into());
        ui.set_update_status_version("0.2.0".into());
        ui.set_update_action_kind("restart".into());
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
    ui.set_update_status_kind("installed".into());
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
