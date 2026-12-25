//! The window: photos on the left, their values on the right.
mod dialogs;
pub mod form;
pub mod item;
mod map;
mod restore;
pub mod theme;
mod thumbs;
mod viewer;
pub mod widgets;

use crate::engine::{Engine, Job, Outcome, Photo};
use crate::exiftool;
use crate::fields::{self as f, FIELDS, GROUPS, Values, field, normalize};
use crate::places::Places;
use crate::store::{Preset, Store};
use form::{Form, Input, Look, in_words, summary_keys};
use futures_util::StreamExt;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;
use gtk::{gdk, gio, glib};
use item::{Item, SHOW, Tile};
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use theme::Theme;
use widgets::{Wrap, button, dropdown, icon, icon_button, set_text, toggle};

pub use dialogs::{Chooser, Dialog, Manager};
pub use map::MapDialog;
pub use restore::RestoreDialog;

pub const APP_ID: &str = "io.github.drremai.Retag";
const SORT: [(&str, &str); 4] = [("name", "Name, A to Z"), ("nameDown", "Name, Z to A"), ("oldest", "Oldest first"), ("newest", "Newest first")];
/// Thumbnails out of sight are dropped beyond this many bytes
const MEMORY: usize = 250_000_000;

/// Hands a counted copy of the app to a signal handler
macro_rules! on {
    ($app:ident, |$($arg:pat_param),*| $body:expr) => {{
        let $app = $app.clone();
        move |$($arg),*| { let $app = &$app; $body }
    }};
    ($from:ident => $app:ident, $extra:ident, |$($arg:pat_param),*| $body:expr) => {{
        let ($app, $extra) = ($from.clone(), $extra.clone());
        move |$($arg),*| { let $app = &$app; $body }
    }};
    ($from:ident => $app:ident, async move $body:block) => {{
        let $app = $from.clone();
        async move $body
    }};
}
pub(crate) use on;

pub fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}
/// Without a connection for screen readers, as on a bare system, GTK 4.24 crashes when asked to announce something
fn can_announce(window: &gtk::ApplicationWindow) -> bool {
    use glib::translate::{ToGlibPtr, from_glib_full};
    let accessible: &gtk::Accessible = window.upcast_ref();
    // The call may answer with nothing, which the usual wrapper does not allow for
    let context: Option<gtk::ATContext> = unsafe { from_glib_full(gtk::ffi::gtk_accessible_get_at_context(accessible.to_glib_none().0)) };
    context.is_some_and(|c| c.type_().name() != "GtkTestATContext")
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Shared {
    pub mixed: bool,
    pub value: String,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Say {
    Info,
    Bad,
    Working,
    Undo,
}

pub struct App {
    pub engine: Arc<Engine>,
    pub store: Store,
    pub places: Places,
    pub window: gtk::ApplicationWindow,
    /// Everything but the dialogs, which lie over it
    main: gtk::Box,
    layers: gtk::Overlay,
    /// What lies over the window, and where the keyboard was before
    over: RefCell<Vec<(gtk::Widget, Option<gtk::Widget>)>>,
    pub viewer: viewer::Viewer,
    pub theme: Rc<Theme>,
    theme_button: gtk::Button,
    /// Parts that move or shrink in a narrow window
    selectbar: gtk::Box,
    looks: gtk::Box,
    panes: gtk::Box,
    panel: gtk::Box,
    foot: gtk::Box,
    fitted: Cell<(i32, i32)>,

    all: gio::ListStore,
    by_path: RefCell<HashMap<PathBuf, Item>>,
    filter: gtk::CustomFilter,
    sorter: gtk::CustomSorter,
    view: Rc<View>,
    pub selection: gtk::MultiSelection,
    pub grid: gtk::GridView,
    pub area: gtk::Stack,
    pub nothing: gtk::Label,
    pub show: gtk::DropDown,
    show_around: gtk::Overlay,
    show_names: gtk::StringList,
    pub sort: gtk::DropDown,
    pub size: gtk::Scale,
    tiles: RefCell<Vec<glib::WeakRef<Tile>>>,
    loader: thumbs::Loader,
    memory: Cell<usize>,

    pub form: Form,
    pub edits: RefCell<Values>,
    shared: RefCell<BTreeMap<&'static str, Shared>>,
    pub presets: RefCell<Vec<Preset>>,
    pub chips: gtk::Box,
    chips_help: gtk::Label,
    manage: gtk::Button,
    fill_from: gtk::Button,
    pub settings: RefCell<Map<String, Value>>,

    pub count: gtk::Label,
    pub select_all: gtk::Button,
    pub select_none: gtk::Button,
    pub remove: gtk::Button,
    pub status: gtk::Box,
    pub status_text: gtk::Label,
    pub status_undo: gtk::Button,
    progress: gtk::ProgressBar,
    status_timer: RefCell<Option<glib::SourceId>>,
    pub summary: gtk::Label,
    pub discard: gtk::Button,
    pub write: gtk::Button,
    pub undo: gtk::Button,
    pub restore: gtk::Button,

    pub writing: Cell<bool>,
    /// Set while the window itself changes a control, so it is not taken for the person's doing
    quiet: Cell<bool>,
}
struct View {
    show: Cell<&'static str>,
    sort: Cell<&'static str>,
}

/* ---------- Building ---------- */

pub fn run() -> glib::ExitCode {
    let data = std::env::var_os("RETAG_DATA").map(PathBuf::from);
    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    if data.is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    let data = data.unwrap_or_else(|| glib::user_data_dir().join("retag"));
    let gtk_app = gtk::Application::builder().application_id(APP_ID).flags(flags).build();
    let open: Rc<RefCell<Option<Rc<App>>>> = Rc::default();
    let start = move |gtk_app: &gtk::Application, files: &[gio::File]| {
        let known = open.borrow().clone();
        let app = known.or_else(|| App::open(gtk_app, &data).map_err(|e| refuse(gtk_app, &e)).ok());
        if let Some(app) = app {
            open.replace(Some(app.clone()));
            app.window.present();
            let paths: Vec<PathBuf> = files.iter().filter_map(FileExt::path).collect();
            glib::spawn_future_local(async move { app.add_paths(paths).await });
        }
    };
    let start = Rc::new(start);
    let on_open = start.clone();
    gtk_app.connect_activate(move |a| start(a, &[]));
    gtk_app.connect_open(move |a, files, _| on_open(a, files));
    gtk_app.run()
}

/// Without ExifTool or a place for its data the app cannot do anything
fn refuse(gtk_app: &gtk::Application, why: &str) {
    let hold = gtk_app.hold();
    let alert = gtk::AlertDialog::builder().message("Retag cannot start").detail(why).buttons(["Close"]).build();
    let window = gtk::ApplicationWindow::builder().application(gtk_app).title("Retag").build();
    glib::spawn_future_local(async move {
        let _ = alert.choose_future(Some(&window)).await;
        window.destroy();
        drop(hold);
    });
}

impl App {
    pub fn open(gtk_app: &gtk::Application, data: &Path) -> Result<Rc<Self>, String> {
        let program = exiftool::find().ok_or(if cfg!(windows) {
            "ExifTool, which reads and writes the metadata, was not found. It belongs in the folder “exiftool” next to retag.exe. Unpack the whole download again and start Retag from there."
        } else {
            "ExifTool, which reads and writes the metadata, was not found. Install the package perl-image-exiftool (Arch) or libimage-exiftool-perl (Debian, Ubuntu) and start Retag again."
        })?;
        let store = Store::new(data).map_err(|e| format!("Presets and settings cannot be saved in {}: {e}", data.display()))?;
        let engine = Arc::new(Engine::new(data, program));
        engine.tool.version()?;
        shumate::functions::set_user_agent(Some(crate::places::AGENT));
        Theme::prepare();
        let (loader, thumbs) = thumbs::Loader::start(&engine);
        let app = Rc::new(Self::build(gtk_app, engine, store, loader));
        app.connect(thumbs);
        app.start();
        Ok(app)
    }

    fn build(gtk_app: &gtk::Application, engine: Arc<Engine>, store: Store, loader: thumbs::Loader) -> Self {
        let (presets, settings) = (store.presets(), store.settings());
        let known = |list: &'static [(&'static str, &'static str)], v: &Value| list.iter().find(|(k, _)| v.as_str() == Some(k)).map(|(k, _)| *k);
        let view = Rc::new(View { show: Cell::new("all"), sort: Cell::new(settings.get("sort").and_then(|v| known(&SORT, v)).unwrap_or("name")) });

        let all = gio::ListStore::new::<Item>();
        let filter = gtk::CustomFilter::new(glib::clone!(#[strong] view, move |o| {
            let item = o.downcast_ref::<Item>().expect("only photos");
            // A photo with a problem stays in sight, whatever the filter, so its message can be read
            item.fits(view.show.get()) || item.problem().is_some()
        }));
        let sorter = gtk::CustomSorter::new(glib::clone!(#[strong] view, move |a, b| {
            let (a, b) = (a.downcast_ref::<Item>().expect("only photos"), b.downcast_ref::<Item>().expect("only photos"));
            match view.sort.get() {
                "nameDown" => b.by_name(a),
                "oldest" => a.by_date(b, false),
                "newest" => a.by_date(b, true),
                _ => a.by_name(b),
            }.into()
        }));
        let filtered = gtk::FilterListModel::new(Some(all.clone()), Some(filter.clone()));
        let sorted = gtk::SortListModel::new(Some(filtered), Some(sorter.clone()));
        let selection = gtk::MultiSelection::new(Some(sorted));

        // What to look at
        let show_names = gtk::StringList::new(&SHOW.map(|(_, text)| text));
        let show = dropdown(&show_names, false);
        show.set_tooltip_text(Some("Show only the photos that still lack something. RAW files are left out, because they are never changed."));
        let sort = dropdown(&gtk::StringList::new(&SORT.map(|(_, text)| text)), false);
        sort.set_tooltip_text(Some("Order"));
        let size = gtk::Scale::with_range(gtk::Orientation::Horizontal, 140.0, 380.0, 8.0);
        size.set_width_request(104);
        size.set_tooltip_text(Some("Photo size"));
        for (w, name) in [(show.upcast_ref::<gtk::Widget>(), "Which photos to show"), (sort.upcast_ref(), "Order"), (size.upcast_ref(), "Photo size")] {
            w.update_property(&[gtk::accessible::Property::Label(name)]);
        }
        let pick = |name: &str, d: &gtk::DropDown| {
            let sign = icon(name);
            sign.set_halign(gtk::Align::Start);
            sign.set_can_target(false);
            let o = gtk::Overlay::builder().child(d).valign(gtk::Align::Center).css_classes(["pick"]).build();
            o.add_overlay(&sign);
            o
        };
        let show_around = pick("filter-list", &show);
        let sizes = gtk::Box::builder().spacing(8).margin_start(8).css_classes(["size"]).build();
        sizes.append(&icon("photo-size-select-large"));
        sizes.append(&size);
        let looks = gtk::Box::builder().spacing(8).build();
        for w in [show_around.upcast_ref::<gtk::Widget>(), pick("sort", &sort).upcast_ref(), sizes.upcast_ref()] {
            looks.append(w);
        }
        let count = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["count"]).build();
        let select_all = icon_button("select-all", "Select all (Ctrl+A)");
        let select_none = icon_button("deselect", "Select none (Ctrl+Shift+A)");
        let remove = icon_button("playlist-remove", "Take off this list (Delete). The files stay where they are.");
        let chosen = gtk::Box::builder().build();
        for b in [&select_all, &select_none, &remove] {
            chosen.append(b);
        }
        let first = gtk::Box::builder().spacing(16).build();
        for w in [count.upcast_ref::<gtk::Widget>(), looks.upcast_ref(), chosen.upcast_ref()] {
            first.append(w);
        }
        let selectbar = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).css_classes(["selectbar"]).build();
        selectbar.append(&first);

        let grid = gtk::GridView::builder().tab_behavior(gtk::ListTabBehavior::Item).model(&selection).enable_rubberband(true).min_columns(1).vexpand(true).css_classes(["photos"]).build();
        grid.update_property(&[gtk::accessible::Property::Label("Photos")]);
        let scroll = gtk::ScrolledWindow::builder().child(&grid).hscrollbar_policy(gtk::PolicyType::Never).overlay_scrolling(false).build();
        let blank = |parts: &[&gtk::Widget]| {
            let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).valign(gtk::Align::Center).halign(gtk::Align::Center).css_classes(["empty"]).build();
            for w in parts {
                w.set_halign(gtk::Align::Center);
                b.append(*w);
            }
            b
        };
        let art = icon("add-photo-alternate");
        art.add_css_class("art");
        let words = |class: &str, text: &str| gtk::Label::builder().label(text).wrap(true).max_width_chars(62).justify(gtk::Justification::Center).css_classes([class]).build();
        let nothing = words("h2", "");
        let show_all = button("tonal", None, "Show all photos");
        show_all.set_action_name(Some("win.show-all"));
        let area = gtk::Stack::builder().vexpand(true).hhomogeneous(false).vhomogeneous(false).build();
        area.add_named(&blank(&[art.upcast_ref(), words("h1", "Drop your exported photos here").upcast_ref(), words("help", "Add single photos or whole folders. You can add RAW files too, to copy their metadata. They are never changed.").upcast_ref()]), Some("empty"));
        area.add_named(&blank(&[nothing.upcast_ref(), show_all.upcast_ref()]), Some("nothing"));
        area.add_named(&scroll, Some("photos"));
        let left = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).overflow(gtk::Overflow::Hidden).css_classes(["pane"]).build();
        left.append(&selectbar);
        left.append(&area);

        // Values
        let form = Form::new();
        let chips = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        chips.set_layout_manager(Some(Wrap::default()));
        let chips_help = gtk::Label::builder().label("Open a section below, fill it in and choose “Save as preset”.").xalign(0.0).wrap(true).css_classes(["help"]).build();
        let both = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_end(12).build();
        both.append(&chips);
        both.append(&chips_help);
        let manage = icon_button("edit", "Edit presets");
        let fill_from = button("text", Some("content-copy"), "Copy from a photo");
        fill_from.set_tooltip_text(Some("Take values from any photo, such as the place from a phone picture"));
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        head.append(&gtk::Label::builder().label("Presets").xalign(0.0).hexpand(true).css_classes(["h2"]).build());
        head.append(&fill_from);
        head.append(&manage);
        let presets_box = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).css_classes(["presets"]).build();
        presets_box.append(&head);
        presets_box.append(&gtk::ScrolledWindow::builder().child(&both).hscrollbar_policy(gtk::PolicyType::Never).overlay_scrolling(false).propagate_natural_height(true).max_content_height(152).build());
        let summary = gtk::Label::builder().xalign(0.0).wrap(true).hexpand(true).css_classes(["help"]).build();
        let discard = button("text", None, "Discard");
        let write = button("filled", Some("check"), "Write");
        write.set_tooltip_text(Some("Ctrl+S"));
        let buttons = gtk::Box::builder().spacing(8).halign(gtk::Align::End).build();
        buttons.append(&discard);
        buttons.append(&write);
        let foot = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).css_classes(["commit"]).build();
        foot.append(&summary);
        foot.append(&buttons);
        // Something inside wants to grow, but the panel as a whole keeps its width
        let panel = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(false).overflow(gtk::Overflow::Hidden).css_classes(["pane"]).build();
        panel.append(&presets_box);
        panel.append(&gtk::ScrolledWindow::builder().child(&form.root).hscrollbar_policy(gtk::PolicyType::Never).overlay_scrolling(false).vexpand(true).css_classes(["form"]).build());
        panel.append(&foot);

        // Top of the window. The logo opens what has no place elsewhere.
        let logo = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        logo.append(&gtk::Image::builder().icon_name(APP_ID).pixel_size(36).build());
        logo.append(&gtk::Label::builder().label("Retag").css_classes(["wordmark"]).build());
        let brand = gtk::MenuButton::builder().child(&logo).valign(gtk::Align::Center).css_classes(["brand"]).tooltip_text("About Retag").primary(true)
            .popover(&widgets::menu(&[(Some("folder-open"), "Folder with presets and settings", "win.data"), (Some("notes"), "About Retag", "win.about")])).build();
        let undo = button("text", Some("undo"), "Undo last write");
        let restore = button("tonal", Some("settings-backup-restore"), "Restore from RAW");
        let add_inside = widgets::inside(Some("add"), "Add", 8);
        let arrow = icon("arrow-drop-down");
        arrow.set_pixel_size(24);
        add_inside.append(&arrow);
        let add_menu = widgets::menu(&[(Some("add-photo-alternate"), "Photos", "win.add-photos"), (Some("create-new-folder"), "A whole folder", "win.add-folder")]);
        add_menu.set_halign(gtk::Align::End);
        let add = gtk::MenuButton::builder().child(&add_inside).popover(&add_menu).valign(gtk::Align::Center).css_classes(["btn", "filled", "with-icon"]).tooltip_text("Add photos (Ctrl+O)").build();
        let theme_button = icon_button("routine", "");
        let bar = gtk::Box::builder().spacing(8).css_classes(["topbar"]).build();
        let controls = |side| {
            let c = gtk::WindowControls::builder().side(side).valign(gtk::Align::Center).build();
            c.bind_property("empty", &c, "visible").invert_boolean().sync_create().build();
            // The bar has its own logo, so the small one that some systems put beside the buttons is left out
            if let Some(system) = gtk::Settings::default() {
                system.bind_property("gtk-decoration-layout", &c, "decoration-layout").sync_create()
                    .transform_to(|_, layout: Option<String>| Some(layout.map(|l| l.split(':').map(|side| side.split(',').filter(|x| !["icon", "menu", "appmenu"].contains(x)).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(":")))).build();
            }
            c
        };
        for w in [controls(gtk::PackType::Start).upcast_ref::<gtk::Widget>(), brand.upcast_ref(), gtk::Box::builder().hexpand(true).build().upcast_ref(), undo.upcast_ref(), restore.upcast_ref(), add.upcast_ref(), theme_button.upcast_ref(), controls(gtk::PackType::End).upcast_ref()] {
            bar.append(w);
        }
        let panes = gtk::Box::builder().spacing(16).margin_start(16).margin_end(16).margin_bottom(16).vexpand(true).build();
        panes.append(&left);
        panes.append(&panel);
        let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
        main.append(&gtk::WindowHandle::builder().child(&bar).build());
        main.append(&panes);

        // What is going on
        let status_text = gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).max_width_chars(80).build();
        let status_undo = button("text", None, "Undo");
        let status = gtk::Box::builder().spacing(8).halign(gtk::Align::Start).valign(gtk::Align::End).visible(false).css_classes(["snackbar"]).build();
        status.append(&status_text);
        status.append(&status_undo);
        let progress = gtk::ProgressBar::builder().visible(false).valign(gtk::Align::Start).can_target(false).css_classes(["progress"]).build();
        progress.update_property(&[gtk::accessible::Property::Label("Progress")]);
        // Lets the window get narrower than its parts need right now, for they only move once it has. See fit().
        let shrink = gtk::ScrolledWindow::builder().child(&main).hscrollbar_policy(gtk::PolicyType::External).vscrollbar_policy(gtk::PolicyType::External).build();
        let layers = gtk::Overlay::builder().child(&shrink).build();
        layers.add_overlay(&status);
        layers.add_overlay(&progress);

        let (w, h) = (settings.get("width").and_then(Value::as_i64).unwrap_or(1360), settings.get("height").and_then(Value::as_i64).unwrap_or(860));
        let window = gtk::ApplicationWindow::builder().application(gtk_app).title("Retag").child(&layers).default_width(w as i32).default_height(h as i32).width_request(480).height_request(360).css_classes(["retag"]).build();
        // The bar on top is part of the window, so that dialogs can lie over it. This takes the place of the usual one.
        window.set_titlebar(Some(&gtk::Box::builder().visible(false).build()));
        if settings.get("maximized") == Some(&json!(true)) {
            window.maximize();
        }
        let theme = Theme::new(&window, settings.get("theme").and_then(Value::as_str));

        Self {
            engine, store, places: Places::default(), window, main, layers, over: RefCell::default(), viewer: viewer::Viewer::new(),
            theme, theme_button, selectbar, looks, panes, panel, foot, fitted: Cell::default(),
            all, by_path: RefCell::default(), filter, sorter, view, selection, grid, area, nothing, show, show_around, show_names, sort, size,
            tiles: RefCell::default(), loader, memory: Cell::default(),
            form, edits: RefCell::default(), shared: RefCell::default(), presets: RefCell::new(presets), chips, chips_help, manage, fill_from, settings: RefCell::new(settings),
            count, select_all, select_none, remove, status, status_text, status_undo, progress, status_timer: RefCell::default(),
            summary, discard, write, undo, restore, writing: Cell::default(), quiet: Cell::default(),
        }
    }

    fn connect(self: &Rc<Self>, mut thumbs: futures_channel::mpsc::UnboundedReceiver<thumbs::Ready>) {
        let app = self;
        // Tiles
        let factory = gtk::SignalListItemFactory::new();
        let cell = |o: &glib::Object| o.downcast_ref::<gtk::ListItem>().expect("a cell of the grid").clone();
        factory.connect_setup(on!(app, |_, o| {
            let tile = Tile::default();
            tile.set_size(app.size.value() as i32);
            app.tiles.borrow_mut().push(tile.downgrade());
            tile.zoom().connect_clicked(glib::clone!(#[weak] app, #[weak] tile, move |_| if let Some(item) = tile.item() { app.open_viewer(&item) }));
            cell(o).set_child(Some(&tile));
        }));
        factory.connect_bind(on!(app, |_, o| {
            let c = cell(o);
            if let (Some(tile), Some(item)) = (c.child().and_downcast::<Tile>(), c.item().and_downcast::<Item>()) {
                tile.bind(&item);
                app.want_thumb(&item);
            }
        }));
        factory.connect_unbind(on!(app, |_, o| {
            if let Some(tile) = cell(o).child().and_downcast::<Tile>() {
                let item = tile.item();
                tile.unbind();
                if let Some(item) = item.filter(|i| i.imp().bound.get() == 0) && app.loader.forget(&item.photo().path) {
                    item.imp().thumb_width.set(0);
                }
            }
        }));
        factory.connect_teardown(on!(app, |_, _| app.tiles.borrow_mut().retain(|t| t.upgrade().is_some())));
        app.grid.set_factory(Some(&factory));
        glib::spawn_future_local(on!(self => app, async move {
            while let Some(ready) = thumbs.next().await {
                app.got_thumb(ready);
            }
        }));

        app.selection.connect_selection_changed(on!(app, |_, _, _| app.render()));
        app.selection.connect_items_changed(on!(app, |_, _, _, _| if !app.quiet.get() { app.render() }));
        app.grid.connect_activate(on!(app, |_, at| if let Some(item) = app.at(at) { app.open_viewer(&item) }));
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        keys.connect_key_pressed(on!(app, |_, key, _, state| {
            let plain = !state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::ALT_MASK);
            match key {
                gdk::Key::space if plain && let Some(item) = app.focused() => app.open_viewer(&item),
                gdk::Key::Delete => app.remove_selected(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }));
        app.grid.add_controller(keys);

        // Filter, order, size
        app.show.connect_selected_notify(on!(app, |d| if !app.quiet.get() && let Some((k, _)) = SHOW.get(d.selected() as usize) { app.show_only(k) }));
        app.sort.connect_selected_notify(on!(app, |d| if !app.quiet.get() && let Some((k, _)) = SORT.get(d.selected() as usize) {
            app.view.sort.set(k);
            app.remember("sort", json!(k));
            app.sorter.changed(gtk::SorterChange::Different);
        }));
        app.size.connect_value_changed(on!(app, |s| {
            app.resize(s.value() as i32);
            if !app.quiet.get() {
                app.remember("size", json!(s.value() as i32));
            }
        }));
        app.select_all.connect_clicked(on!(app, |_| { app.selection.select_all(); }));
        app.select_none.connect_clicked(on!(app, |_| { app.selection.unselect_all(); }));
        app.remove.connect_clicked(on!(app, |_| app.remove_selected()));

        // Values
        for b in &app.form.fields {
            let key = b.field.key;
            match &b.input {
                Input::Line(e) => {
                    e.connect_changed(on!(app, |_| app.typed(key)));
                    // Enter moves on, so a value can be typed and tidied without the mouse
                    e.connect_activate(on!(app, |_| { app.window.child_focus(gtk::DirectionType::TabForward); }));
                }
                Input::Text(v, _) => { v.buffer().connect_changed(on!(app, |_| app.typed(key))); }
            }
            b.reset.connect_clicked(on!(app, |_| app.reset(key)));
            let focus = gtk::EventControllerFocus::new();
            focus.connect_leave(on!(app, |_| app.tidy(key)));
            b.widget().add_controller(focus);
            let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
            keys.connect_key_pressed(on!(app, |_, k, _, state| {
                let edited = app.edits.borrow().contains_key(key);
                let undo = k == gdk::Key::Escape && edited;
                let clear = k == gdk::Key::Delete && state.contains(gdk::ModifierType::CONTROL_MASK) && !edited && !app.is_blank(key);
                if undo || clear {
                    app.reset(key);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }));
            b.widget().add_controller(keys);
            if let Some(days) = &b.calendar {
                days.connect_day_selected(on!(app, |c| if !app.quiet.get() {
                    let b = app.form.field(key);
                    let time = f::parse_date(&b.text()).map_or("12:00:00".into(), |t| f::format_date(t)[11..].to_string());
                    let d = c.date();
                    b.set_text(&format!("{:04}-{:02}-{:02} {time}", d.year(), d.month(), d.day_of_month()));
                }));
            }
        }
        for s in &app.form.sections {
            let id = s.id;
            s.save.connect_clicked(on!(app, |_| { glib::spawn_future_local(on!(app => app, async move { app.save_preset(id).await })); }));
            s.head.connect_clicked(on!(app, |_| {
                let all = &app.form.sections;
                if let Some(s) = all.iter().find(|s| s.id == id) {
                    s.set_open(!s.is_open());
                }
                let open: Vec<&str> = all.iter().filter(|s| s.is_open()).map(|s| s.id).collect();
                app.remember("open", json!(open));
            }));
        }
        app.form.map.connect_clicked(on!(app, |_| { MapDialog::open(app); }));
        app.manage.connect_clicked(on!(app, |_| { Manager::open(app); }));
        app.fill_from.connect_clicked(on!(app, |_| { glib::spawn_future_local(on!(app => app, async move { app.pick_source().await })); }));

        // Writing
        app.discard.connect_clicked(on!(app, |_| { app.edits.borrow_mut().clear(); app.render(); }));
        app.write.connect_clicked(on!(app, |_| { glib::spawn_future_local(on!(app => app, async move { app.write_edits().await })); }));
        app.restore.connect_clicked(on!(app, |_| { RestoreDialog::open(app); }));
        for b in [&app.undo, &app.status_undo] {
            b.connect_clicked(on!(app, |_| { glib::spawn_future_local(on!(app => app, async move { app.undo_last().await })); }));
        }

        // Actions with a shortcut or a place in a menu
        let action = |name: &str, keys: &[&str], run: Box<dyn Fn(&Rc<Self>)>| {
            let a = gio::SimpleAction::new(name, None);
            // Shortcuts have no say while a dialog is open
            a.connect_activate(on!(app, |_, _| if app.over.borrow().is_empty() { run(app) }));
            app.window.add_action(&a);
            if let Some(g) = app.window.application() {
                g.set_accels_for_action(&format!("win.{name}"), keys);
            }
        };
        action("add-photos", &["<Control>o"], Box::new(|app| { glib::spawn_future_local(on!(app => app, async move { app.pick_photos().await })); }));
        action("add-folder", &["<Control><Shift>o"], Box::new(|app| { glib::spawn_future_local(on!(app => app, async move { app.pick_photo_folder().await })); }));
        action("show-all", &[], Box::new(|app| app.show_only("all")));
        action("write", &["<Control>s"], Box::new(|app| if app.write.is_sensitive() { app.write.emit_clicked() }));
        action("data", &[], Box::new(|app| gtk::FileLauncher::new(Some(&gio::File::for_path(app.store.dir()))).launch(Some(&app.window), gio::Cancellable::NONE, |_| {})));
        action("about", &[], Box::new(|app| app.about()));
        app.theme_button.connect_clicked(on!(app, |_| { app.theme.next(); app.remember("theme", json!(app.theme.choice().0)); app.render_theme(); }));
        app.window.connect_realize(on!(app, |w| if let Some(s) = w.surface() {
            // The parts can only move once this round of placing them is over
            s.connect_layout(on!(app, |_, _, _| { let app = app.clone(); glib::idle_add_local_once(move || app.fit()); }));
        }));

        let files = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        files.connect_drop(on!(app, |_, value, _, _| {
            let Ok(list) = value.get::<gdk::FileList>() else { return false };
            let paths: Vec<PathBuf> = list.files().iter().filter_map(FileExt::path).collect();
            glib::spawn_future_local(on!(app => app, async move { app.add_paths(paths).await }));
            true
        }));
        let sheet = app.selectbar.parent().expect("the left side");
        files.connect_enter(glib::clone!(#[weak] sheet, #[upgrade_or] gdk::DragAction::empty(), move |_, _, _| { toggle(&sheet, "dropping", true); gdk::DragAction::COPY }));
        files.connect_leave(move |_| toggle(&sheet, "dropping", false));
        app.window.add_controller(files);

        app.window.connect_close_request(on!(app, |w| {
            if app.writing.get() {
                let d = Dialog::new(app, "Still writing to your photos", None, 420);
                d.add(&dialogs::help("Close the window once it has finished."));
                let keep = d.clone();
                d.open(None, move || drop(keep));
                return glib::Propagation::Stop;
            }
            let mut s = app.settings.borrow().clone();
            s.insert("maximized".into(), json!(w.is_maximized()));
            if !w.is_maximized() {
                s.insert("width".into(), json!(w.width()));
                s.insert("height".into(), json!(w.height()));
            }
            let _ = app.store.save_settings(&s);
            glib::Propagation::Proceed
        }));
        viewer::Viewer::connect(app);
    }

    fn start(self: &Rc<Self>) {
        self.quietly(|| {
            let s = self.settings.borrow();
            for section in &self.form.sections {
                section.set_open(s.get("open").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x == section.id)));
            }
            self.sort.set_selected(SORT.iter().position(|(k, _)| *k == self.view.sort.get()).unwrap_or(0) as u32);
            self.size.set_value(s.get("size").and_then(Value::as_f64).unwrap_or(188.0).clamp(140.0, 380.0));
        });
        self.resize(self.size.value() as i32);
        self.render_theme();
        self.fit();
        self.build_chips();
        self.render();
    }

    pub(crate) fn quietly<R>(&self, work: impl FnOnce() -> R) -> R {
        let before = self.quiet.replace(true);
        let r = work();
        self.quiet.set(before);
        r
    }
    fn render_theme(&self) {
        let (_, name, text) = self.theme.choice();
        self.theme_button.set_icon_name(&format!("retag-{name}-symbolic"));
        self.theme_button.set_tooltip_text(Some(text));
        self.theme_button.update_property(&[gtk::accessible::Property::Label(text)]);
    }

    /* ---------- Layers ---------- */

    pub(crate) fn lay_over(&self, layer: &impl IsA<gtk::Widget>) {
        let before = gtk::prelude::GtkWindowExt::focus(&self.window);
        for (below, _) in self.over.borrow().iter() {
            below.set_can_focus(false);
        }
        self.main.set_can_focus(false);
        self.status.set_can_focus(false);
        self.over.borrow_mut().push((layer.clone().upcast(), before));
        self.layers.add_overlay(layer);
    }
    pub(crate) fn lift(&self, layer: &impl IsA<gtk::Widget>) {
        let mut over = self.over.borrow_mut();
        let Some(at) = over.iter().position(|(w, _)| w == layer.upcast_ref::<gtk::Widget>()) else { return };
        let (_, before) = over.remove(at);
        match over.last() {
            Some((below, _)) => below.set_can_focus(true),
            None => {
                self.main.set_can_focus(true);
                self.status.set_can_focus(true);
            }
        }
        drop(over);
        self.layers.remove_overlay(layer);
        if let Some(w) = before.filter(WidgetExt::is_mapped) {
            w.grab_focus();
        }
    }
    /// The same steps as the window gets narrower: a second line above the photos, less room on the right and short buttons on top, and at last the values below the photos
    fn fit(&self) {
        let size = if self.window.width() > 0 { (self.window.width(), self.window.height()) } else { self.window.default_size() };
        if self.fitted.replace(size) == size {
            return;
        }
        let (width, height) = size;
        let stacked = width < 860;
        let direction = |vertical| if vertical { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal };
        self.panes.set_orientation(direction(stacked));
        self.foot.set_orientation(direction(!stacked));
        self.panel.set_size_request(if stacked { -1 } else if width < 960 { 340 } else { 408 }, if stacked { (height - 104) * 11 / 20 } else { -1 });
        let first = self.selectbar.first_child().and_downcast::<gtk::Box>().expect("the first line");
        let two = self.looks.parent().as_ref() != Some(first.upcast_ref());
        if two != (width < 1240) {
            self.looks.unparent();
            if two {
                first.insert_child_after(&self.looks, Some(&self.count));
            } else {
                self.selectbar.append(&self.looks);
            }
        }
        for b in [&self.undo, &self.restore] {
            if let Some(words) = b.child().and_then(|c| c.last_child()) {
                words.set_visible(width >= 900);
            }
        }
    }

    pub(crate) fn remember(&self, key: &str, value: Value) {
        self.settings.borrow_mut().insert(key.into(), value);
        if let Err(e) = self.store.save_settings(&self.settings.borrow()) {
            self.say(&format!("The settings could not be saved: {e}"), Say::Bad);
        }
    }
    pub(crate) fn setting(&self, key: &str) -> Option<PathBuf> {
        self.settings.borrow().get(key).and_then(Value::as_str).map(PathBuf::from).filter(|p| p.is_dir())
    }

    /* ---------- Status ---------- */

    pub fn say(&self, text: &str, how: Say) {
        if let Some(old) = self.status_timer.take() {
            old.remove();
        }
        self.status_text.set_text(text);
        toggle(&self.status, "bad", how == Say::Bad);
        self.status_undo.set_visible(how == Say::Undo);
        self.status.set_visible(true);
        if how == Say::Working {
            return;
        }
        if can_announce(&self.window) {
            self.window.announce(text, gtk::AccessibleAnnouncementPriority::Medium);
        }
        let seconds = if how == Say::Info { 5 } else { 15 };
        let status = self.status.clone();
        self.status_timer.replace(Some(glib::timeout_add_local(Duration::from_secs(seconds), move || {
            status.set_visible(false);
            glib::ControlFlow::Continue
        })));
    }
    fn set_progress(&self, done: usize, total: usize) {
        self.progress.set_visible(done < total);
        self.progress.set_fraction(if total > 0 { done as f64 / total as f64 } else { 0.0 });
    }

    /* ---------- Photos ---------- */

    fn at(&self, position: u32) -> Option<Item> {
        self.selection.item(position).and_downcast()
    }
    pub(crate) fn position(&self, item: &Item) -> Option<u32> {
        (0..self.selection.n_items()).find(|i| self.at(*i).as_ref() == Some(item))
    }
    pub fn item(&self, path: &Path) -> Option<Item> {
        self.by_path.borrow().get(path).cloned()
    }
    /// The photo the keyboard is on
    pub fn focused(&self) -> Option<Item> {
        gtk::prelude::GtkWindowExt::focus(&self.window)?.first_child().and_downcast::<Tile>()?.item()
    }
    pub fn selected(&self) -> Vec<Item> {
        let set = self.selection.selection();
        (0..set.size() as u32).filter_map(|n| self.at(set.nth(n))).collect()
    }
    pub(crate) fn targets(&self) -> Vec<Item> {
        self.selected().into_iter().filter(Item::is_target).collect()
    }

    async fn pick_photos(self: Rc<Self>) {
        let kinds = gtk::FileFilter::new();
        kinds.set_name(Some("Photos"));
        for x in crate::engine::WRITABLE.iter().chain(crate::engine::RAW) {
            kinds.add_suffix(x);
        }
        let filters = gio::ListStore::from_iter([kinds]);
        let d = gtk::FileDialog::builder().title("Add photos").accept_label("Add").filters(&filters).build();
        if let Some(p) = self.setting("photoFolder") {
            d.set_initial_folder(Some(&gio::File::for_path(p)));
        }
        if let Ok(list) = d.open_multiple_future(Some(&self.window)).await {
            let paths: Vec<PathBuf> = (0..list.n_items()).filter_map(|i| list.item(i).and_downcast::<gio::File>()?.path()).collect();
            if let Some(folder) = paths.first().and_then(|p| p.parent()) {
                self.remember("photoFolder", json!(folder.to_string_lossy()));
            }
            self.add_paths(paths).await;
        }
    }
    async fn pick_photo_folder(self: Rc<Self>) {
        if let Some(folder) = self.pick_folder("Add a folder of photos", "photoFolder").await {
            self.add_paths(vec![folder]).await;
        }
    }
    pub(crate) async fn pick_folder(&self, title: &str, setting: &str) -> Option<PathBuf> {
        let d = gtk::FileDialog::builder().title(title).build();
        if let Some(p) = self.setting(setting) {
            d.set_initial_folder(Some(&gio::File::for_path(p)));
        }
        let folder = d.select_folder_future(Some(&self.window)).await.ok()?.path()?;
        self.remember(setting, json!(folder.to_string_lossy()));
        Some(folder)
    }

    pub async fn add_paths(self: Rc<Self>, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.say("Looking for photos", Say::Working);
        let engine = self.engine.clone();
        let all = gio::spawn_blocking(move || engine.expand(&paths)).await.unwrap_or_default();
        let none = all.is_empty();
        let fresh: Vec<PathBuf> = all.into_iter().filter(|p| self.item(p).is_none()).collect();
        if fresh.is_empty() {
            return if none { self.say("No photos found there that this app can read", Say::Bad) } else { self.say("Those photos are already on the list", Say::Info) };
        }
        let items: Vec<Item> = fresh.iter().map(|p| Item::new(p)).collect();
        self.by_path.borrow_mut().extend(fresh.iter().cloned().zip(items.iter().cloned()));
        self.quietly(|| self.all.extend_from_slice(&items));
        self.show_only("all");

        let (tx, mut rx) = futures_channel::mpsc::unbounded::<Photo>();
        let engine = self.engine.clone();
        let total = fresh.len();
        let reading = gio::spawn_blocking(move || {
            crate::engine::parallel(&fresh, |_, p| { let _ = tx.unbounded_send(engine.read(p)); });
        });
        let mut done = 0;
        while let Some(photo) = rx.next().await {
            if let Some(item) = self.item(&photo.path) {
                item.update(Some(photo), None);
                self.want_thumb(&item);
            }
            done += 1;
            self.set_progress(done, total);
        }
        let _ = reading.await;
        if !matches!(self.view.sort.get(), "name" | "nameDown") {
            self.sorter.changed(gtk::SorterChange::Different);
        }
        // New exports are selected straight away, ready to tag
        let chosen = gtk::Bitset::new_empty();
        for i in 0..self.selection.n_items() {
            if self.at(i).is_some_and(|x| x.is_target() && items.contains(&x)) {
                chosen.add(i);
            }
        }
        self.selection.set_selection(&chosen, &gtk::Bitset::new_range(0, self.selection.n_items()));
        self.say(&format!("Added {}", plural(total, "photo")), Say::Info);
        self.render();
        self.grid.grab_focus();
    }

    pub fn remove_selected(&self) {
        let gone = self.selected();
        if self.writing.get() || gone.is_empty() {
            return;
        }
        for item in &gone {
            self.by_path.borrow_mut().remove(&item.photo().path);
            self.loader.forget(&item.photo().path);
            self.memory.set(self.memory.get() - item.imp().thumb_bytes.take());
        }
        self.quietly(|| self.all.retain(|o| o.downcast_ref::<Item>().is_some_and(|i| !gone.contains(i))));
        self.render();
    }

    pub fn show_only(&self, what: &'static str) {
        self.view.show.set(what);
        self.quietly(|| self.filter.changed(gtk::FilterChange::Different));
        self.render();
    }
    fn resize(&self, size: i32) {
        // Enough columns for any screen, without keeping far more tiles than fit
        self.grid.set_max_columns((3840 / size).max(1) as u32);
        for t in self.tiles.borrow().iter().filter_map(glib::WeakRef::upgrade) {
            t.set_size(size);
        }
        for item in self.by_path.borrow().values().filter(|i| i.imp().bound.get() > 0) {
            self.want_thumb(item);
        }
    }

    /* ---------- Thumbnails ---------- */

    fn want_thumb(&self, item: &Item) {
        let i = item.imp();
        // A little larger than its box, in steps, so moving the size control does not load everything again each time
        let width = (self.size.value() as i32 * self.window.scale_factor() * 5 / 4 + 159) / 160 * 160;
        if item.is_loading() || i.bound.get() == 0 || i.thumb_failed.get() || i.thumb_width.get() >= width {
            return;
        }
        i.thumb_width.set(width);
        let p = item.photo();
        self.loader.ask(thumbs::Wish { path: p.path.clone(), raw: p.raw, turn: p.turn, width });
    }
    fn got_thumb(&self, ready: thumbs::Ready) {
        let Some(item) = self.item(&ready.path) else { return };
        let i = item.imp();
        if ready.width < i.thumb_width.get() {
            return; // a sharper one is on its way
        }
        let Some(pixels) = ready.pixels else {
            i.thumb_failed.set(true);
            return item.set_revision(item.revision() + 1);
        };
        self.memory.set(self.memory.get() + pixels.size() - i.thumb_bytes.replace(pixels.size()));
        item.set_thumb(Some(pixels.texture()));
        if self.memory.get() > MEMORY {
            for old in self.by_path.borrow().values().filter(|x| x.imp().bound.get() == 0 && x.thumb().is_some()) {
                old.set_thumb(gdk::Texture::NONE);
                old.imp().thumb_width.set(0);
                self.memory.set(self.memory.get() - old.imp().thumb_bytes.take());
            }
        }
    }

    /* ---------- Editing ---------- */

    pub(crate) fn shared(&self, key: &str) -> Shared {
        self.shared.borrow().get(key).cloned().unwrap_or_default()
    }
    fn is_blank(&self, key: &str) -> bool {
        let s = self.shared(key);
        !s.mixed && s.value.is_empty()
    }
    fn typed(&self, key: &'static str) {
        if self.quiet.get() {
            return;
        }
        let text = self.form.field(key).text();
        let now = self.shared(key);
        // Emptying a box that was empty is no change, while emptying one with a value removes it
        if text.is_empty() && (now.mixed || now.value.is_empty()) {
            self.edits.borrow_mut().remove(key);
        } else {
            self.edits.borrow_mut().insert(key, text);
        }
        self.render_field(key, true);
        self.render_rest();
    }
    /// Once the person leaves a box, what they typed is tidied, or said to be wrong
    fn tidy(&self, key: &'static str) {
        let Some(text) = self.edits.borrow().get(key).cloned() else { return };
        if let Ok(value) = normalize(key, &text) {
            let now = self.shared(key);
            if !now.mixed && now.value == value {
                self.edits.borrow_mut().remove(key); // back to what it was
            } else {
                self.edits.borrow_mut().insert(key, value);
            }
        }
        self.render_field(key, false);
        self.render_rest();
    }
    fn reset(&self, key: &'static str) {
        let was_edited = self.edits.borrow_mut().remove(key).is_some();
        if !was_edited {
            self.edits.borrow_mut().insert(key, String::new());
        }
        self.render();
        self.form.field(key).focus();
    }
    pub(crate) fn fill(&self, values: impl IntoIterator<Item = (&'static str, String)>) {
        self.edits.borrow_mut().extend(values);
        self.render();
    }

    /* ---------- Showing ---------- */

    pub fn render(&self) {
        // What the selected photos hold: one shared value, or several
        let photos: Vec<Item> = self.selected().into_iter().filter(|i| !i.is_loading() && i.photo().error.is_none()).collect();
        let mut shared = BTreeMap::new();
        for key in FIELDS.iter().filter(|x| !x.action).map(|x| x.key) {
            let mut s = Shared::default();
            for (n, item) in photos.iter().enumerate() {
                let p = item.photo();
                let v = p.values.get(key).map_or("", String::as_str);
                if n == 0 {
                    s.value = v.into();
                } else if s.value != v {
                    s = Shared { mixed: true, value: String::new() };
                    break;
                }
            }
            shared.insert(key, s);
        }
        self.shared.replace(shared);
        for x in &FIELDS {
            self.render_field(x.key, false);
        }
        self.render_rest();

        let (total, shown) = (self.all.n_items() as usize, self.selection.n_items() as usize);
        let show = self.view.show.get();
        self.quietly(|| {
            let at = SHOW.iter().position(|(k, _)| *k == show).unwrap_or(0) as u32;
            for (i, (k, text)) in SHOW.iter().enumerate() {
                let n = self.by_path.borrow().values().filter(|x| x.fits(k)).count();
                let text = if total > 0 { format!("{text} ({n})") } else { text.to_string() };
                if self.show_names.string(i as u32).as_deref() != Some(&text) {
                    self.show_names.splice(i as u32, 1, &[&text]);
                }
            }
            self.show.set_selected(at);
        });
        self.nothing.set_text(&match show {
            "bare" => "Every photo has some metadata now".into(),
            "credit" => "Every photo names its photographer now".into(),
            check => format!("Every photo has a {check} now"),
        });
        self.area.set_visible_child_name(if total == 0 { "empty" } else if shown == 0 { "nothing" } else { "photos" });
        let chosen = self.selection.selection().size() as usize;
        self.count.set_text(&match (chosen, show) {
            (0, "all") => plural(total, "photo"),
            (0, _) => format!("{shown} of {}", plural(total, "photo")),
            _ => format!("{chosen} of {shown} selected"),
        });
        self.selectbar.set_visible(total > 0);
        toggle(&self.show_around, "on", show != "all");
        self.select_all.set_sensitive(chosen < shown);
        self.select_none.set_sensitive(chosen > 0);
        self.remove.set_sensitive(chosen > 0 && !self.writing.get());
    }

    fn render_field(&self, key: &'static str, typing: bool) {
        let b = self.form.field(key);
        let now = self.shared(key);
        let edit = self.edits.borrow().get(key).cloned();
        let problem = edit.as_ref().filter(|_| !typing).and_then(|e| normalize(key, e).err()).unwrap_or("");
        if !typing {
            self.quietly(|| b.set_text(&f::shown(key, edit.as_deref().unwrap_or(&now.value))));
        }
        let removing = edit.as_deref() == Some("");
        let placeholder = if removing { "Will be removed" } else if now.mixed { if b.field.wide { "Different in each photo" } else { "Varies" } } else { b.field.hint };
        b.look(&Look {
            edited: edit.is_some(),
            can_reset: edit.is_some() || now.mixed || !now.value.is_empty(),
            placeholder,
            telling: removing || (now.mixed && edit.is_none()),
            message: problem,
        });
        if let Some(days) = &b.calendar
            && let Some(d) = f::parse_date(edit.as_deref().unwrap_or(&now.value)).and_then(|t| glib::DateTime::from_unix_utc(t).ok())
        {
            // Setting the property `date` instead would need GTK 4.20
            self.quietly(|| days.select_day(&d));
        }
    }

    fn wrong(&self) -> Vec<String> {
        self.edits.borrow().iter().filter(|(k, v)| normalize(k, v).is_err()).filter_map(|(k, _)| field(k)).map(|x| x.label.to_lowercase()).collect()
    }
    fn render_rest(&self) {
        self.render_chips();
        for s in &self.form.sections {
            self.render_section(s);
        }
        let targets = self.targets().len();
        let changes = self.edits.borrow().len();
        let wrong = self.wrong();
        let raws = self.selected().iter().filter(|i| i.photo().raw).count();
        let writing = self.writing.get();
        self.summary.set_text(&if self.all.n_items() == 0 {
            "Add photos to see and change their metadata.".into()
        } else if !wrong.is_empty() {
            format!("Check {}.", wrong.join(", "))
        } else if changes == 0 {
            "Pick a preset or fill in a field.".into()
        } else if targets == 0 {
            format!("{} ready. Select the photos to write to.", plural(changes, "change"))
        } else if raws > 0 {
            format!("{} ready. {} will be left alone.", plural(changes, "change"), plural(raws, "RAW file"))
        } else {
            format!("{} ready.", plural(changes, "change"))
        });
        set_text(&self.write, &if targets > 0 && changes > 0 { format!("Write to {}", plural(targets, "photo")) } else { "Write".into() });
        self.write.set_sensitive(!writing && targets > 0 && changes > 0 && wrong.is_empty());
        self.discard.set_sensitive(!writing && changes > 0);
        self.restore.set_sensitive(!writing && targets > 0);
        self.fill_from.set_sensitive(!writing);
        let undo = self.engine.undo_count();
        self.undo.set_sensitive(!writing && undo > 0);
        self.undo.set_tooltip_text((undo > 0).then(|| format!("Puts {} back exactly as before", plural(undo, "photo"))).as_deref());
    }

    /// One line per section saying what the selected photos hold, with pending changes already counted in
    fn render_section(&self, s: &form::Section) {
        let edits = self.edits.borrow();
        let keys = || FIELDS.iter().filter(|x| x.group == s.id);
        let changed: Vec<_> = keys().filter(|x| edits.contains_key(x.key)).collect();
        let wrong: Vec<String> = changed.iter().filter(|x| normalize(x.key, &edits[x.key]).is_err()).map(|x| x.label.to_lowercase()).collect();
        let current = |key: &str| edits.get(key).map_or_else(|| self.shared(key), |e| Shared { mixed: false, value: normalize(key, e).unwrap_or_else(|_| e.clone()) });
        let mut mixed = false;
        let mut parts = Vec::new();
        for key in summary_keys(s.id) {
            let now = current(key);
            mixed |= now.mixed;
            if !now.value.is_empty() {
                parts.push(in_words(key, &now.value));
            }
        }
        let mut text = parts.join(", ");
        if text.is_empty() && let Some((x, v)) = keys().map(|x| (x, current(x.key).value)).find(|(_, v)| !v.is_empty()) {
            text = format!("{}: {v}", x.label);
        }
        if mixed && changed.is_empty() {
            text = if text.is_empty() { "Different in each photo".into() } else { format!("{text}, the rest differs") };
        }
        if !wrong.is_empty() {
            text = format!("Check {}", wrong.join(", "));
        } else if text.is_empty() {
            text = if !changed.is_empty() { "Will be removed" } else if mixed { "Different in each photo" } else { "Not set" }.into();
        }
        s.summary.set_text(&text.replace('\n', " "));
        toggle(&s.root, "wrong", !wrong.is_empty());
        toggle(&s.root, "changed", !changed.is_empty());
        s.badge.set_visible(!changed.is_empty());
        s.badge.set_text(&changed.len().to_string());
        s.badge.set_tooltip_text(Some(&plural(changed.len(), "change")));
    }

    /* ---------- Writing ---------- */

    pub(crate) async fn work(self: &Rc<Self>, total: usize, verb: &str, job: impl FnOnce(&Engine) -> Result<Vec<Outcome>, String> + Send + 'static) -> bool {
        if self.writing.replace(true) {
            return false;
        }
        self.engine.done.store(0, std::sync::atomic::Ordering::SeqCst);
        self.render();
        let ticker = glib::timeout_add_local(Duration::from_millis(80), {
            let app = self.clone();
            move || {
                let done = app.engine.done.load(std::sync::atomic::Ordering::SeqCst);
                app.set_progress(done, total.max(1));
                app.say(&format!("Writing {done} of {total}"), Say::Working);
                glib::ControlFlow::Continue
            }
        });
        let engine = self.engine.clone();
        let results = gio::spawn_blocking(move || job(&engine)).await.unwrap_or_else(|_| Err("Something went wrong while writing. Undo puts back what was already written.".into()));
        ticker.remove();
        self.set_progress(0, 0);
        self.writing.set(false);
        let results = match results {
            Ok(r) => r,
            Err(e) => {
                self.render();
                self.say(&e, Say::Bad);
                return false;
            }
        };
        let bad = results.iter().filter(|r| r.error.is_some()).count();
        let good = results.len() - bad;
        let items: Vec<Item> = results.iter().filter_map(|r| self.item(&r.path)).collect();
        for r in results {
            if let Some(item) = self.item(&r.path) {
                item.update(r.photo, r.error);
            }
        }
        self.settle();
        if bad > 0 {
            let first = if good > 0 { format!("{verb} {}. ", plural(good, "photo")) } else { String::new() };
            self.say(&format!("{first}{} had a problem, shown under the photo.", plural(bad, "photo")), Say::Bad);
            return false;
        }
        let show = self.view.show.get();
        let gone = items.iter().filter(|i| !i.fits(show)).count();
        let under = SHOW.iter().find(|(k, _)| *k == show).map_or("", |(_, t)| t);
        let tail = match gone {
            0 => String::new(),
            1 if good == 1 => format!(". It is no longer under “{under}”."),
            n if n == good => format!(". They are no longer under “{under}”."),
            n => format!(". {n} of them {} no longer under “{under}”.", if n == 1 { "is" } else { "are" }),
        };
        self.say(&format!("{verb} {}{tail}", plural(good, "photo")), Say::Undo);
        true
    }
    /// Values changed, so photos may belong elsewhere or nowhere in the view
    fn settle(&self) {
        self.quietly(|| {
            if self.view.show.get() != "all" {
                self.filter.changed(gtk::FilterChange::Different);
            }
            if !matches!(self.view.sort.get(), "name" | "nameDown") {
                self.sorter.changed(gtk::SorterChange::Different);
            }
        });
        self.render();
    }

    pub async fn write_edits(self: Rc<Self>) {
        let edits: Option<Values> = self.edits.borrow().iter().map(|(k, v)| Some((*k, normalize(k, v).ok()?))).collect();
        let (Some(edits), targets) = (edits, self.targets()) else { return };
        if edits.is_empty() || targets.is_empty() {
            return;
        }
        let jobs: Vec<Job> = targets.iter().map(|t| Job { path: t.photo().path.clone(), edits: edits.clone(), ..Job::default() }).collect();
        if self.work(jobs.len(), "Written to", move |e| e.apply(&jobs)).await {
            self.edits.borrow_mut().clear();
        } else {
            // Moving the time twice by accident would be easy, so that one never stays behind
            self.edits.borrow_mut().remove("shift");
        }
        self.render();
    }

    pub async fn undo_last(self: Rc<Self>) {
        if self.writing.replace(true) {
            return;
        }
        self.render();
        self.say("Putting the photos back", Say::Working);
        let engine = self.engine.clone();
        let result = gio::spawn_blocking(move || engine.undo()).await.unwrap_or_else(|_| Err("Something went wrong while undoing".into()));
        self.writing.set(false);
        match result {
            Ok(u) => {
                let (back, left) = (u.photos.len(), u.skipped.len());
                for p in u.photos {
                    if let Some(item) = self.item(&p.path) {
                        item.update(Some(p), None);
                    }
                }
                for (path, why) in u.skipped {
                    if let Some(item) = self.item(&path) {
                        item.update(None, Some(why));
                    }
                }
                self.settle();
                let tail = if left > 0 { format!(" {} changed or moved since and stayed as is.", plural(left, "photo")) } else { String::new() };
                self.say(&format!("Put {} back as before.{tail}", plural(back, "photo")), if left > 0 { Say::Bad } else { Say::Info });
            }
            Err(e) => {
                self.render();
                self.say(&e, Say::Bad);
            }
        }
    }

    /* ---------- Presets ---------- */

    fn is_on(&self, p: &Preset) -> bool {
        let edits = self.edits.borrow();
        p.fields.iter().all(|(k, v)| edits.get(k.as_str()).is_some_and(|e| normalize(k, e).as_ref() == Ok(v)))
    }
    pub(crate) fn build_chips(self: &Rc<Self>) {
        while let Some(c) = self.chips.first_child() {
            self.chips.remove(&c);
        }
        let order = |p: &Preset| GROUPS.iter().position(|g| g.id == p.group);
        let mut presets = self.presets.borrow().clone();
        presets.sort_by_cached_key(|p| (order(p), p.name.to_lowercase()));
        for p in &presets {
            let inside = widgets::inside(Some(form::group_icon(&p.group)), &p.name, 8);
            if let Some(label) = inside.last_child().and_downcast::<gtk::Label>() {
                label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            }
            let b = gtk::ToggleButton::builder().child(&inside).name(&p.id).tooltip_text(describe(p)).css_classes(["chip"]).build();
            b.update_property(&[gtk::accessible::Property::Label(&p.name)]);
            let id = p.id.clone();
            b.connect_clicked(on!(self => app, id, |_| app.toggle_preset(&id)));
            self.chips.append(&b);
        }
        self.chips.set_visible(!presets.is_empty());
        self.chips_help.set_visible(presets.is_empty());
        self.manage.set_visible(!presets.is_empty());
        self.render_chips();
    }
    pub fn chip(&self, name: &str) -> Option<gtk::ToggleButton> {
        let id = self.presets.borrow().iter().find(|p| p.name == name)?.id.clone();
        self.chip_buttons().into_iter().find(|b| b.widget_name() == id)
    }
    fn chip_buttons(&self) -> Vec<gtk::ToggleButton> {
        std::iter::successors(self.chips.first_child(), WidgetExt::next_sibling).filter_map(|c| c.downcast().ok()).collect()
    }
    fn render_chips(&self) {
        for b in self.chip_buttons() {
            let presets = self.presets.borrow();
            let Some(p) = presets.iter().find(|p| b.widget_name() == p.id) else { continue };
            let on = self.is_on(p);
            b.set_active(on);
            if let Some(sign) = b.child().and_then(|c| c.first_child()).and_downcast::<gtk::Image>() {
                sign.set_icon_name(Some(&format!("retag-{}-symbolic", if on { "check" } else { form::group_icon(&p.group) })));
            }
        }
    }
    fn toggle_preset(&self, id: &str) {
        let presets = self.presets.borrow().clone();
        let Some(p) = presets.iter().find(|p| p.id == id) else { return };
        let on = self.is_on(p);
        // Switching from one lens to another must not leave the first one's focal length behind
        for other in presets.iter().filter(|o| o.group == p.group && self.is_on(o)) {
            self.edits.borrow_mut().retain(|k, _| !other.fields.contains_key(*k));
        }
        if !on {
            self.edits.borrow_mut().extend(p.fields.iter().filter_map(|(k, v)| Some((field(k)?.key, v.clone()))));
        }
        self.render();
    }
    pub(crate) fn keep_presets(self: &Rc<Self>) {
        if let Err(e) = self.store.save_presets(&self.presets.borrow()) {
            self.say(&format!("The presets could not be saved: {e}"), Say::Bad);
        }
        self.build_chips();
    }
}
pub(crate) fn describe(p: &Preset) -> String {
    let line = |(k, v): (&String, &String)| Some(format!("{}: {}", field(k)?.label, if v.is_empty() { "remove" } else { v }));
    p.fields.iter().filter_map(line).collect::<Vec<_>>().join("\n")
}
