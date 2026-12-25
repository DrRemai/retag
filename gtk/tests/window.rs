//! Drives the real window from start to finish. Needs a display, for example: xvfb-run -a -s "-screen 0 1400x900x24" cargo test --test window
//! RETAG_SHOTS=<folder> saves a picture of each step. RETAG_ONLINE=1 also tries the map.
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use retag::engine::Engine;
use retag::exiftool;
use retag::ui::{App, APP_ID, Manager, MapDialog, RestoreDialog, item::Item, widgets::text_of};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

struct Drive {
    app: Rc<App>,
    root: PathBuf,
}
impl Drive {
    async fn until(&self, what: &str, check: impl Fn() -> bool) {
        let start = Instant::now();
        while !check() {
            assert!(start.elapsed() < Duration::from_secs(12), "Waited in vain for: {what}. The window says: {}", self.app.status_text.text());
            glib::timeout_future(Duration::from_millis(20)).await;
        }
    }
    async fn said(&self, text: &str) {
        self.until(&format!("message “{text}”"), || !self.app.writing.get() && self.app.status_text.text().contains(text)).await;
    }
    fn names(&self) -> Vec<String> {
        (0..self.app.selection.n_items()).map(|i| self.app.selection.item(i).and_downcast::<Item>().unwrap().name()).collect()
    }
    fn chosen(&self) -> Vec<String> {
        self.app.selected().iter().map(Item::name).collect()
    }
    fn photo(&self, name: &str) -> Item {
        self.app.item(&self.root.join("exports").join(name)).unwrap()
    }
    fn at(&self, name: &str) -> u32 {
        self.names().iter().position(|n| n == name).unwrap() as u32
    }
    fn state(&self, name: &str) -> String {
        self.photo(name).state().0
    }
    fn value(&self, key: &str) -> String {
        self.app.form.field(key).text()
    }
    async fn enter(&self, key: &str, text: &str) {
        let b = self.app.form.field(key);
        self.app.form.sections.iter().find(|s| s.id == b.field.group).unwrap().set_open(true);
        self.until("the field to show", || b.widget().is_mapped()).await;
        b.focus();
        b.set_text(text);
        self.app.grid.grab_focus();
        glib::timeout_future(Duration::from_millis(1)).await;
    }
    fn show(&self, n: u32) {
        self.app.show.set_selected(n);
    }
    async fn shot(&self, name: &str) {
        let Some(dir) = std::env::var_os("RETAG_SHOTS") else { return };
        glib::timeout_future(Duration::from_millis(400)).await;
        let w = &self.app.window;
        let shot = gtk::Snapshot::new();
        gtk::WidgetPaintable::new(Some(w)).snapshot(&shot, w.width().into(), w.height().into());
        let texture = w.renderer().unwrap().render_texture(shot.to_node().unwrap(), None);
        texture.save_to_png(Path::new(&dir).join(format!("{name}.png"))).unwrap();
    }
    /// The way a person makes the window smaller
    #[cfg(windows)]
    fn resize(&self, width: i32, height: i32) {
        use gtk::glib::translate::ToGlibPtr;
        use std::ffi::c_void;
        unsafe extern "C" {
            fn gdk_win32_surface_get_handle(surface: *mut c_void) -> *mut c_void;
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn SetWindowPos(window: *mut c_void, after: *mut c_void, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
        }
        const ONLY_SIZE: u32 = 0x2 | 0x4 | 0x10;
        let (surface, scale) = (self.app.window.surface().unwrap(), self.app.window.scale_factor());
        let surface: *mut gdk::ffi::GdkSurface = surface.to_glib_none().0;
        unsafe { SetWindowPos(gdk_win32_surface_get_handle(surface.cast()), std::ptr::null_mut(), 0, 0, width * scale, height * scale, ONLY_SIZE) };
    }
    #[cfg(not(windows))]
    fn resize(&self, width: i32, height: i32) {
        self.app.window.set_default_size(width, height);
    }
    /// Sends a key to whatever listens for it on this widget
    fn press(&self, w: &impl IsA<gtk::Widget>, key: gdk::Key) {
        let all = w.observe_controllers();
        for i in 0..all.n_items() {
            if let Some(c) = all.item(i).and_downcast::<gtk::EventControllerKey>() {
                c.emit_by_name::<bool>("key-pressed", &[&gtk::glib::translate::IntoGlib::into_glib(key), &0u32, &gdk::ModifierType::empty()]);
            }
        }
    }
}

fn fixtures(root: &Path) {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test");
    let put = |from: &str, to: &str| {
        let to = root.join(to);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(base.join(from), to).unwrap();
    };
    for n in ["DSC01234.jpg", "DSC01234_16x9.jpg", "Lake.jpg"] {
        put("base.jpeg", &format!("exports/{n}"));
    }
    put("base.png", "exports/DSC01234_phone.png");
    put("base.tiff", "raw/DSC01234.ARW");
    put("base.jpeg", "phone.jpg");
    let e = Engine::new(&root.join("tmp"), exiftool::find().expect("ExifTool is installed"));
    let tag = |file: &str, args: &[&str]| {
        let mut all: Vec<Vec<u8>> = args.iter().map(|a| a.as_bytes().to_vec()).collect();
        all.extend([b"-n".to_vec(), b"-overwrite_original".to_vec(), exiftool::path_arg(&root.join(file))]);
        assert_eq!(e.raw_tool.run(&all).unwrap().error(), None);
    };
    tag("raw/DSC01234.ARW", &["-Make=SONY", "-Model=ILCE-7M3", "-LensModel=FE 35mm F1.8", "-FNumber=2.8", "-ExposureTime=0.004", "-ISO=100", "-DateTimeOriginal=2026:08:14 18:42:07"]);
    tag("phone.jpg", &["-EXIF:GPSLatitude=46.9", "-EXIF:GPSLatitudeRef=N", "-EXIF:GPSLongitude=17.89", "-EXIF:GPSLongitudeRef=E"]);
}

async fn story(d: Drive) {
    let app = &d.app;
    d.until("the window to appear", || app.window.width() > 0).await;
    let (width, height) = (app.window.width(), app.window.height());
    assert!(width > 1000 && height > 640, "The window test needs a larger screen, the window only got {width} x {height}");
    assert_eq!(app.area.visible_child_name().as_deref(), Some("empty"));
    d.shot("01-empty").await;

    // Adding a folder selects what is new
    app.clone().add_paths(vec![d.root.join("exports")]).await;
    d.said("Added 4").await;
    d.until("four thumbnails", || d.names().iter().all(|n| d.photo(n).thumb().is_some())).await;
    assert_eq!(d.names(), ["DSC01234.jpg", "DSC01234_16x9.jpg", "DSC01234_phone.png", "Lake.jpg"]);
    assert_eq!(d.chosen().len(), 4);
    assert_eq!(d.state("Lake.jpg"), "No metadata");
    d.shot("02-added").await;
    app.clone().add_paths(vec![d.root.join("exports")]).await;
    d.said("already on the list").await;

    // Restoring
    let r = RestoreDialog::open(app);
    r.clone().look_in(d.root.join("raw")).await;
    assert_eq!(r.matches.borrow().len(), 4);
    assert_eq!(text_of(&r.dialog.ok), "Restore 3 photos");
    d.shot("03-restore").await;
    r.dialog.ok.emit_clicked();
    d.said("Restored 3 photos").await;
    assert_eq!(d.value("model"), "");
    d.shot("04-restored").await;

    // Filter
    d.show(3);
    assert_eq!(d.names(), ["Lake.jpg"]);
    assert_eq!(d.chosen(), ["Lake.jpg"], "hidden photos are not selected");
    assert_eq!(app.count.text(), "1 of 1 selected");
    d.enter("lensModel", "Test lens").await;
    d.shot("05-filter").await;
    app.write.emit_clicked();
    d.said("It is no longer under “No lens”").await;
    assert_eq!(d.names(), [""; 0]);
    assert_eq!(app.nothing.text(), "Every photo has a lens now");
    assert!(!app.write.is_sensitive());
    d.shot("06-nothing").await;
    app.status_undo.emit_clicked();
    d.said("Put 1 photo back").await;
    assert_eq!(d.names(), ["Lake.jpg"], "undo brings it back under the filter");
    d.show(5);
    app.select_none.emit_clicked();
    assert_eq!(app.count.text(), "4 of 4 photos");
    d.show(0);

    // Order
    app.sort.set_selected(1);
    assert_eq!(d.names(), ["Lake.jpg", "DSC01234_phone.png", "DSC01234_16x9.jpg", "DSC01234.jpg"]);
    for n in [2, 3] {
        app.sort.set_selected(n);
        assert_eq!(d.names()[3], "Lake.jpg", "no date comes last");
    }
    app.sort.set_selected(0);

    // Size
    app.size.set_value(380.0);
    d.until("sharper thumbnails", || d.photo("Lake.jpg").thumb().unwrap().width() > 400).await;
    d.shot("07-large-tiles").await;
    app.size.set_value(188.0);

    // Large preview
    app.grid.emit_by_name::<()>("activate", &[&0u32]);
    assert!(app.viewer.is_open());
    assert_eq!((app.viewer.name.text().as_str(), app.viewer.count.text().as_str()), ("DSC01234.jpg", "1 of 4"));
    d.until("the full picture", || app.viewer.sharp.get()).await;
    d.shot("08-viewer").await;
    d.press(&app.viewer.root, gdk::Key::Right);
    d.press(&app.viewer.root, gdk::Key::Right);
    assert_eq!(app.viewer.name.text(), "DSC01234_phone.png");
    d.until("the next picture", || app.viewer.sharp.get()).await;
    d.press(&app.viewer.root, gdk::Key::space);
    assert!(!app.viewer.is_open());
    d.until("the keyboard on the photo last seen", || app.focused().is_some_and(|i| i.name() == "DSC01234_phone.png")).await;
    assert_eq!(d.chosen(), [""; 0], "looking does not select");

    // Typed values, with one that is wrong
    app.selection.select_item(d.at("Lake.jpg"), true);
    app.form.sections[0].set_open(true);
    app.form.sections[1].set_open(true);
    app.form.sections[2].set_open(true);
    d.enter("model", "ILCE-7M3").await;
    d.enter("lensModel", "FE 85mm F1.8").await;
    d.enter("focalLength", "85mm").await;
    assert_eq!(d.value("focalLength"), "85", "tidied after typing");
    d.enter("exposureTime", "fast").await;
    assert!(!app.write.is_sensitive());
    assert!(app.form.field("exposureTime").root.has_css_class("invalid"));
    assert_eq!(app.summary.text(), "Check shutter (s).");
    d.shot("09-wrong").await;
    d.enter("exposureTime", "1/60").await;
    d.enter("date", "2026-08-15 7:10:05").await;
    assert_eq!(d.value("date"), "2026-08-15 07:10:05");

    // Presets
    for (group, name) in [("camera", "ILCE-7M3"), ("lens", "FE 85mm F1.8")] {
        let (dialog, answer) = app.preset_dialog(group).unwrap();
        assert_eq!(dialog.name.text(), name, "the name is suggested");
        d.shot(&format!("10-preset-{group}")).await;
        dialog.dialog.ok.emit_clicked();
        app.store_preset(answer.await.unwrap().unwrap());
    }
    d.said("Saved the preset “FE 85mm F1.8”").await;
    let chip = |name: &str| app.chip(name).unwrap();
    assert!(chip("ILCE-7M3").is_active() && chip("FE 85mm F1.8").is_active());
    chip("FE 85mm F1.8").emit_clicked();
    assert!(!chip("FE 85mm F1.8").is_active());
    assert_eq!(d.value("lensModel"), "");
    chip("FE 85mm F1.8").emit_clicked();
    assert_eq!(d.value("focalLength"), "85");

    // The place of a phone picture
    let (dialog, answer) = app.copy_dialog(d.root.join("phone.jpg")).await.unwrap();
    d.shot("11-copy").await;
    dialog.dialog.ok.emit_clicked();
    app.edits.borrow_mut().extend(answer.await.unwrap().unwrap().fields);
    app.render();
    assert_eq!(d.value("gps"), "46.90000, 17.89000");
    d.shot("12-ready").await;

    // Writing one, then all
    app.write.emit_clicked();
    d.said("Written to 1 photo").await;
    assert!(app.edits.borrow().is_empty());
    assert_eq!(d.value("focalLength"), "85");
    app.select_all.emit_clicked();
    d.shot("13-mixed").await;
    d.enter("city", "Tihany").await;
    d.enter("addKeywords", "balaton, nyár").await;
    d.enter("artist", "Test Person").await;
    assert_eq!(text_of(&app.write), "Write to 4 photos");
    app.write.emit_clicked();
    d.said("Written to 4 photos").await;
    assert_eq!(d.state("Lake.jpg"), "Nothing missing");
    assert_eq!(d.value("keywords"), "balaton, nyár");
    d.shot("14-done").await;
    app.status_undo.emit_clicked();
    d.said("Put 4 photos back").await;
    assert_eq!(d.value("city"), "");

    // What is kept for next time
    let kept = |name: &str| -> serde_json::Value { serde_json::from_slice(&fs::read(d.root.join("data").join(name)).unwrap()).unwrap() };
    assert_eq!(kept("presets.json").as_array().unwrap().len(), 3, "the first one comes with the app");
    assert_eq!((kept("settings.json")["sort"].as_str(), kept("settings.json")["size"].as_i64()), (Some("name"), Some(188)));
    let m = Manager::open(app);
    d.shot("15-manage").await;

    // A dialog keeps the rest of the window out of reach, and hands the keyboard back
    app.grid.grab_focus();
    assert!(gtk::prelude::GtkWindowExt::focus(&app.window).is_some_and(|w| w.is_ancestor(&m.dialog.scrim)), "the keyboard stays in the dialog");
    d.show(5);
    WidgetExt::activate_action(&app.window, "win.show-all", None).unwrap();
    assert_eq!(app.show.selected(), 5, "shortcuts wait until the dialog is closed");
    d.press(&m.dialog.scrim, gdk::Key::Escape);
    assert!(!m.dialog.is_open());
    WidgetExt::activate_action(&app.window, "win.show-all", None).unwrap();
    assert_eq!(app.show.selected(), 0);
    let gone = m.dialog.scrim.downgrade();
    drop(m);
    d.until("the dialog to be cleaned up", || gone.upgrade().is_none()).await;

    // Light, dark, and colours of one's own
    let colour = || { let c = app.count.color(); (c.red(), c.green(), c.blue()) };
    while app.theme.choice().0 != "light" {
        app.theme.next();
    }
    d.until("light colours, with dark text", || colour().0 < 0.3).await;
    while app.theme.choice().0 != "dark" {
        app.theme.next();
    }
    d.until("dark colours, with light text", || colour().0 > 0.7).await;
    d.shot("16-dark").await;
    let own = glib::user_config_dir().join("retag");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("style.css"), "@define-color retag_on_surface #0000ff;").unwrap();
    d.until("the colour from the file", || colour() == (0.0, 0.0, 1.0)).await;
    fs::remove_file(own.join("style.css")).unwrap();
    d.until("the usual colour once the file is gone", || colour().0 > 0.7).await;

    // Narrower than the parts need side by side
    let full = app.window.default_size();
    // On a Mac, only a person can make an open window smaller
    let sizes: &[(i32, i32)] = if cfg!(target_os = "macos") { &[] } else { &[(1000, 600), (640, 700)] };
    for &(width, height) in sizes {
        d.resize(width, height);
        d.until(&format!("the window to shrink to {width}, not {}", app.window.width()), || app.window.width() <= width && app.window.width() > width - 40).await;
        glib::timeout_future(Duration::from_millis(100)).await;
        let b = app.write.compute_bounds(&app.window).unwrap();
        assert!(b.x() > 0.0 && b.x() + b.width() <= app.window.width() as f32 && b.y() + b.height() <= app.window.height() as f32, "the button to write is in sight at {width} x {height}: {b:?}");
        d.shot(&format!("17-width-{width}")).await;
    }
    d.resize(full.0, full.1);
    app.select_none.emit_clicked();

    // Off the list, but not off the disk
    app.selection.select_item(d.at("Lake.jpg"), true);
    app.remove.emit_clicked();
    assert_eq!(d.names().len(), 3);
    assert!(d.root.join("exports/Lake.jpg").exists());

    if std::env::var_os("RETAG_ONLINE").is_some() {
        app.selection.select_all();
        let m = MapDialog::open(app).unwrap();
        m.search.set_text("Tihany");
        m.search.emit_activate();
        d.until("search results", || m.found.row_at_index(0).is_some()).await;
        d.shot("18-results").await;
        m.found.row_at_index(0).and_then(|r| r.child()).and_downcast::<gtk::Button>().unwrap().emit_clicked();
        glib::timeout_future(Duration::from_secs(4)).await;
        d.shot("19-map").await;
        m.dialog.ok.emit_clicked();
        d.until("the place name", || !d.value("city").is_empty()).await;
        println!("place: {}, {}, {}, {}", d.value("gps"), d.value("city"), d.value("state"), d.value("country"));
        d.shot("20-place").await;
    }
}

fn main() {
    let root = std::env::temp_dir().join(format!("retag-window-{}", std::process::id()));
    fixtures(&root);
    // The settings of whoever runs this stay out of it, and stay as they are
    unsafe { std::env::set_var("XDG_CONFIG_HOME", root.join("config")) };
    // A failure ends the test at once, instead of leaving an empty window open
    let (usual, left) = (std::panic::take_hook(), root.clone());
    std::panic::set_hook(Box::new(move |info| {
        usual(info);
        let _ = fs::remove_dir_all(&left);
        std::process::exit(1);
    }));
    // A warning from GTK is a mistake in the app
    static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    glib::log_set_writer_func(|level, fields| {
        let message = fields.iter().find(|f| f.key() == "MESSAGE").and_then(|f| f.value_str()).unwrap_or("");
        if matches!(level, glib::LogLevel::Warning | glib::LogLevel::Critical | glib::LogLevel::Error) {
            eprintln!("{level:?}: {message}");
            // The virtual display of a test machine lacks a few things every desktop has, and taking pictures adds frames
            if !["portal", "dconf", "frame_timings", "MESA", "Vulkan", "accessib", "a11y", "bus"].iter().any(|x| message.contains(x)) {
                WARNED.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        glib::LogWriterOutput::Handled
    });
    let finished = Rc::new(Cell::new(false));
    let gtk_app = gtk::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::NON_UNIQUE).build();
    gtk_app.connect_activate(glib::clone!(#[strong] finished, #[strong] root, move |g| {
        let app = App::open(g, &root.join("data")).unwrap();
        app.window.present();
        let (g, finished, root) = (g.clone(), finished.clone(), root.clone());
        glib::spawn_future_local(async move {
            story(Drive { app: app.clone(), root }).await;
            finished.set(true);
            app.window.close();
            g.quit();
        });
    }));
    glib::timeout_add_seconds_local_once(100, || panic!("The window test took too long"));
    gtk_app.run_with_args(&["retag"]);
    let _ = fs::remove_dir_all(&root);
    assert!(finished.get());
    assert!(!WARNED.load(std::sync::atomic::Ordering::SeqCst), "GTK warned about something, see above");
    println!("Window test passed");
}
