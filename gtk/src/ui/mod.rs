//! The window: photos on the left, their values on the right.
mod dialogs;
pub mod form;
pub mod item;
mod map;
mod restore;
mod thumbs;
mod viewer;

use crate::engine::{Engine, Job, Outcome, Photo};
use crate::exiftool;
use crate::fields::{self as f, FIELDS, GROUPS, Values, field, normalize};
use crate::places::Places;
use crate::store::{Preset, Store};
use form::{Form, Input, Look, in_words, summary_keys, toggle};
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

pub use dialogs::{Chooser, Manager};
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
pub(crate) fn icon_button(icon: &str, label: &str) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(label).build();
    b.update_property(&[gtk::accessible::Property::Label(label)]);
    b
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
    /// The normal view, or one photo large
    pub pages: gtk::Stack,
    pub viewer: viewer::Viewer,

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
    pub chips: gtk::FlowBox,
    chips_help: gtk::Label,
    manage: gtk::Button,
    fill_from: gtk::Button,
    pub settings: RefCell<Map<String, Value>>,

    pub count: gtk::Label,
    pub select_all: gtk::Button,
    pub select_none: gtk::Button,
    pub remove: gtk::Button,
    status: gtk::Revealer,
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
        let program = exiftool::find().ok_or("ExifTool, which reads and writes the metadata, was not found. Install the package perl-image-exiftool (Arch) or libimage-exiftool-perl (Debian, Ubuntu) and start Retag again.")?;
        let store = Store::new(data).map_err(|e| format!("Presets and settings cannot be saved in {}: {e}", data.display()))?;
        let engine = Arc::new(Engine::new(data, program));
        engine.tool.version()?;
        shumate::functions::set_user_agent(Some(crate::places::AGENT));
        gtk::Window::set_default_icon_name(APP_ID);
        if let Some(display) = gdk::Display::default() {
            let css = gtk::CssProvider::new();
            css.load_from_string(include_str!("style.css"));
            gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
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
        let show = gtk::DropDown::builder().model(&show_names).tooltip_text("Show only the photos that still lack something. RAW files are left out, because they are never changed.").build();
        let sort = gtk::DropDown::from_strings(&SORT.map(|(_, text)| text));
        sort.set_tooltip_text(Some("Order"));
        let size = gtk::Scale::with_range(gtk::Orientation::Horizontal, 140.0, 380.0, 8.0);
        size.set_width_request(110);
        size.set_tooltip_text(Some("Photo size"));
        for (w, name) in [(show.upcast_ref::<gtk::Widget>(), "Which photos to show"), (sort.upcast_ref(), "Order"), (size.upcast_ref(), "Photo size")] {
            w.update_property(&[gtk::accessible::Property::Label(name)]);
        }
        let looks = gtk::Box::builder().spacing(6).margin_top(6).margin_bottom(6).margin_start(8).margin_end(8).build();
        looks.append(&show);
        looks.append(&sort);
        looks.append(&gtk::Box::builder().hexpand(true).build());
        looks.append(&size);

        let grid = gtk::GridView::builder().model(&selection).enable_rubberband(true).min_columns(1).vexpand(true).css_classes(["retag-photos"]).build();
        grid.update_property(&[gtk::accessible::Property::Label("Photos")]);
        let scroll = gtk::ScrolledWindow::builder().child(&grid).hscrollbar_policy(gtk::PolicyType::Never).build();
        let blank = |title: &gtk::Label, text: Option<&str>, more: Option<&gtk::Button>| {
            let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).valign(gtk::Align::Center).halign(gtk::Align::Center).margin_start(24).margin_end(24).build();
            title.add_css_class("title-2");
            title.set_wrap(true);
            title.set_justify(gtk::Justification::Center);
            b.append(title);
            if let Some(t) = text {
                b.append(&gtk::Label::builder().label(t).wrap(true).max_width_chars(48).justify(gtk::Justification::Center).css_classes(["dim-label"]).build());
            }
            if let Some(m) = more {
                m.set_halign(gtk::Align::Center);
                b.append(m);
            }
            b
        };
        let nothing = gtk::Label::new(None);
        let area = gtk::Stack::builder().vexpand(true).build();
        area.add_named(&blank(&gtk::Label::new(Some("Drop your exported photos here")), Some("Add single photos or whole folders. You can add RAW files too, to copy their metadata. They are never changed."), None), Some("empty"));
        area.add_named(&blank(&nothing, None, Some(&gtk::Button::builder().label("Show all photos").action_name("win.show-all").build())), Some("nothing"));
        area.add_named(&scroll, Some("photos"));

        // What is going on, and what is selected
        let status_text = gtk::Label::builder().xalign(0.0).hexpand(true).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build();
        let status_undo = gtk::Button::builder().label("Undo").valign(gtk::Align::Center).build();
        let progress = gtk::ProgressBar::builder().visible(false).build();
        let line = gtk::Box::builder().spacing(8).margin_top(8).margin_bottom(8).margin_start(12).margin_end(8).build();
        line.append(&status_text);
        line.append(&status_undo);
        let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
        lines.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        lines.append(&progress);
        lines.append(&line);
        let status = gtk::Revealer::builder().child(&lines).transition_type(gtk::RevealerTransitionType::SlideUp).build();
        let count = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let select_all = icon_button("edit-select-all-symbolic", "Select all (Ctrl+A)");
        let select_none = icon_button("edit-clear-all-symbolic", "Select none (Ctrl+Shift+A)");
        let remove = icon_button("list-remove-symbolic", "Take off this list (Delete). The files stay where they are.");
        let chosen = gtk::ActionBar::new();
        count.set_margin_start(6);
        chosen.pack_start(&count);
        for b in [&remove, &select_none, &select_all] {
            b.add_css_class("flat");
            chosen.pack_end(b);
        }
        let left = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        left.append(&looks);
        left.append(&area);
        left.append(&status);
        left.append(&chosen);

        // Values
        let form = Form::new();
        let chips = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).column_spacing(6).row_spacing(6).max_children_per_line(12).css_classes(["retag-presets"]).build();
        let chips_help = gtk::Label::builder().label("Open a section below, fill it in and choose “Save as preset”.").xalign(0.0).wrap(true).css_classes(["dim-label"]).build();
        let manage = icon_button("document-edit-symbolic", "Edit presets");
        manage.add_css_class("flat");
        let fill_from = gtk::Button::builder().label("Copy from a photo").tooltip_text("Take values from any photo, such as the place from a phone picture").css_classes(["flat"]).build();
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        head.append(&gtk::Label::builder().label("Presets").xalign(0.0).hexpand(true).css_classes(["heading"]).build());
        head.append(&fill_from);
        head.append(&manage);
        let values = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_top(6).margin_bottom(12).margin_start(12).margin_end(12).build();
        for w in [head.upcast_ref::<gtk::Widget>(), chips.upcast_ref(), chips_help.upcast_ref(), form.root.upcast_ref()] {
            values.append(w);
        }
        let summary = gtk::Label::builder().xalign(0.0).wrap(true).margin_start(6).build();
        let discard = gtk::Button::builder().label("Discard").css_classes(["flat"]).build();
        let write = gtk::Button::builder().label("Write").css_classes(["suggested-action"]).tooltip_text("Ctrl+S").build();
        let buttons = gtk::Box::builder().spacing(6).halign(gtk::Align::End).build();
        buttons.append(&discard);
        buttons.append(&write);
        let foot = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).margin_top(8).margin_bottom(8).margin_start(8).margin_end(8).build();
        foot.append(&summary);
        foot.append(&buttons);
        let right = gtk::Box::builder().orientation(gtk::Orientation::Vertical).width_request(340).css_classes(["retag-panel"]).build();
        right.append(&gtk::ScrolledWindow::builder().child(&values).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build());
        right.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        right.append(&foot);

        let main = gtk::Paned::builder().start_child(&left).end_child(&right).shrink_start_child(false).shrink_end_child(false).resize_end_child(false).build();
        let viewer = viewer::Viewer::new();
        let pages = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).transition_duration(120).build();
        pages.add_named(&main, Some("main"));
        pages.add_named(&viewer.root, Some("viewer"));

        // Top of the window
        let add_menu = gio::Menu::new();
        add_menu.append(Some("_Photos…"), Some("win.add-photos"));
        add_menu.append(Some("A whole _folder…"), Some("win.add-folder"));
        let menu = gio::Menu::new();
        menu.append(Some("Open the folder with _presets and settings"), Some("win.data"));
        menu.append(Some("_About Retag"), Some("win.about"));
        let undo = gtk::Button::builder().label("Undo last write").build();
        let restore = gtk::Button::builder().label("Restore from RAW").build();
        let bar = gtk::HeaderBar::new();
        bar.pack_start(&gtk::MenuButton::builder().label("Add").menu_model(&add_menu).tooltip_text("Add photos (Ctrl+O)").build());
        bar.pack_start(&restore);
        bar.pack_end(&gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).primary(true).tooltip_text("Menu").build());
        bar.pack_end(&undo);

        let (w, h) = (settings.get("width").and_then(Value::as_i64).unwrap_or(1180), settings.get("height").and_then(Value::as_i64).unwrap_or(760));
        let window = gtk::ApplicationWindow::builder().application(gtk_app).title("Retag").titlebar(&bar).child(&pages).default_width(w as i32).default_height(h as i32).build();
        if settings.get("maximized") == Some(&json!(true)) {
            window.maximize();
        }
        main.set_position(settings.get("split").and_then(Value::as_i64).map_or(w as i32 - 380, |x| x as i32));

        Self {
            engine, store, places: Places::default(), window, pages, viewer,
            all, by_path: RefCell::default(), filter, sorter, view, selection, grid, area, nothing, show, show_names, sort, size,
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
                    e.connect_icon_release(on!(app, |_, _| app.reset(key)));
                    // Enter moves on, so a value can be typed and tidied without the mouse
                    e.connect_activate(on!(app, |_| { app.window.child_focus(gtk::DirectionType::TabForward); }));
                }
                Input::Text(v, button) => {
                    v.buffer().connect_changed(on!(app, |_| app.typed(key)));
                    button.connect_clicked(on!(app, |_| app.reset(key)));
                }
            }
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
            s.root.connect_expanded_notify(on!(app, |_| if !app.quiet.get() {
                let open: Vec<&str> = app.form.sections.iter().filter(|s| s.root.is_expanded()).map(|s| s.id).collect();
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
            a.connect_activate(on!(app, |_, _| run(app)));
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
        action("about", &[], Box::new(|app| {
            let about = gtk::AboutDialog::builder().transient_for(&app.window).modal(true).program_name("Retag").version(env!("CARGO_PKG_VERSION"))
                .comments("Puts metadata back on exported photos.\nExifTool does the reading and writing.\nMap and place names © OpenStreetMap contributors.").build();
            // The icon only exists once the app is installed
            if gtk::IconTheme::for_display(&WidgetExt::display(&app.window)).has_icon(APP_ID) {
                about.set_logo_icon_name(Some(APP_ID));
            }
            about.present();
        }));

        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        drop.connect_drop(on!(app, |_, value, _, _| {
            let Ok(list) = value.get::<gdk::FileList>() else { return false };
            let paths: Vec<PathBuf> = list.files().iter().filter_map(FileExt::path).collect();
            glib::spawn_future_local(on!(app => app, async move { app.add_paths(paths).await }));
            true
        }));
        app.window.add_controller(drop);

        app.window.connect_close_request(on!(app, |w| {
            if app.writing.get() {
                gtk::AlertDialog::builder().modal(true).message("Still writing to your photos").detail("Close the window once it has finished.").build().show(Some(w));
                return glib::Propagation::Stop;
            }
            let split = app.pages.child_by_name("main").and_downcast::<gtk::Paned>().map(|p| p.position());
            let mut s = app.settings.borrow().clone();
            s.insert("maximized".into(), json!(w.is_maximized()));
            if !w.is_maximized() {
                s.insert("width".into(), json!(w.width()));
                s.insert("height".into(), json!(w.height()));
                s.insert("split".into(), json!(split));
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
                section.root.set_expanded(s.get("open").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x == section.id)));
            }
            self.sort.set_selected(SORT.iter().position(|(k, _)| *k == self.view.sort.get()).unwrap_or(0) as u32);
            self.size.set_value(s.get("size").and_then(Value::as_f64).unwrap_or(188.0).clamp(140.0, 380.0));
        });
        self.resize(self.size.value() as i32);
        self.build_chips();
        self.render();
    }

    pub(crate) fn quietly<R>(&self, work: impl FnOnce() -> R) -> R {
        let before = self.quiet.replace(true);
        let r = work();
        self.quiet.set(before);
        r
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
        toggle(&self.status_text, "error", how == Say::Bad);
        self.status_undo.set_visible(how == Say::Undo);
        self.status.set_reveal_child(true);
        if how == Say::Working {
            return;
        }
        if can_announce(&self.window) {
            self.window.announce(text, gtk::AccessibleAnnouncementPriority::Medium);
        }
        let seconds = if how == Say::Info { 5 } else { 15 };
        let status = self.status.clone();
        self.status_timer.replace(Some(glib::timeout_add_local(Duration::from_secs(seconds), move || {
            status.set_reveal_child(false);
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
        if let Some(folder) = self.pick_folder(&self.window, "Add a folder of photos", "photoFolder").await {
            self.add_paths(vec![folder]).await;
        }
    }
    pub(crate) async fn pick_folder(&self, over: &impl IsA<gtk::Window>, title: &str, setting: &str) -> Option<PathBuf> {
        let d = gtk::FileDialog::builder().title(title).build();
        if let Some(p) = self.setting(setting) {
            d.set_initial_folder(Some(&gio::File::for_path(p)));
        }
        let folder = d.select_folder_future(Some(over)).await.ok()?.path()?;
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
        self.show.set_sensitive(total > 0);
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
            message: problem,
            wrong: !problem.is_empty(),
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
        self.write.set_label(&if targets > 0 && changes > 0 { format!("Write to {}", plural(targets, "photo")) } else { "Write".into() });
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
        toggle(&s.summary, "error", !wrong.is_empty());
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
            let inside = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            inside.append(&gtk::Image::from_icon_name(form::group_icon(&p.group)));
            inside.append(&gtk::Label::builder().label(&p.name).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(28).build());
            let b = gtk::ToggleButton::builder().child(&inside).name(&p.id).tooltip_text(describe(p)).build();
            b.update_property(&[gtk::accessible::Property::Label(&p.name)]);
            let id = p.id.clone();
            b.connect_clicked(on!(self => app, id, |_| app.toggle_preset(&id)));
            self.chips.append(&gtk::FlowBoxChild::builder().child(&b).focusable(false).halign(gtk::Align::Start).build());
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
        (0..).map_while(|i| self.chips.child_at_index(i)).filter_map(|c| c.child().and_downcast()).collect()
    }
    fn render_chips(&self) {
        for b in self.chip_buttons() {
            let on = self.presets.borrow().iter().find(|p| b.widget_name() == p.id).is_some_and(|p| self.is_on(p));
            b.set_active(on);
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
