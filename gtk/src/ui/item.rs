//! One photo on the list, and the tile that shows it.
use crate::engine::Photo;
use super::widgets::{Frame, icon, icon_button};
use crate::fields::Values;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::path::Path;

/// What a finished photo should have: key, and the word for it when it is missing
pub const CHECKS: [&str; 5] = ["camera", "lens", "date", "place", "credit"];
pub fn has(v: &Values, check: &str) -> bool {
    let any = |keys: &[&str]| keys.iter().any(|k| v.contains_key(k));
    match check {
        "camera" => any(&["model"]),
        "lens" => any(&["lensModel"]),
        "date" => any(&["date"]),
        "place" => any(&["gps", "city"]),
        _ => any(&["artist", "copyright"]),
    }
}
/// The choices of the filter
pub const SHOW: [(&str, &str); 7] = [("all", "All photos"), ("bare", "No metadata"), ("camera", "No camera"), ("lens", "No lens"), ("date", "No date"), ("place", "No place"), ("credit", "No credit")];

mod imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::Item)]
    pub struct Item {
        pub photo: RefCell<Photo>,
        pub loading: Cell<bool>,
        pub problem: RefCell<Option<String>>,
        pub order: OnceCell<[glib::FilenameCollationKey; 2]>,
        /// How many tiles show this photo right now
        pub bound: Cell<u32>,
        /// Width the thumbnail was asked for, and the memory it takes
        pub thumb_width: Cell<i32>,
        pub thumb_bytes: Cell<usize>,
        pub thumb_failed: Cell<bool>,
        #[property(get, set)]
        revision: Cell<u32>,
        #[property(get, set, nullable)]
        thumb: RefCell<Option<gtk::gdk::Texture>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Item {
        const NAME: &'static str = "RetagItem";
        type Type = super::Item;
    }
    #[glib::derived_properties]
    impl ObjectImpl for Item {}

    #[derive(Default)]
    pub struct Tile {
        pub frame: Frame,
        pub blank: gtk::Label,
        pub zoom: OnceCell<gtk::Button>,
        pub name: gtk::Label,
        pub complete: OnceCell<gtk::Image>,
        pub sub: gtk::Label,
        pub note: gtk::Label,
        pub item: RefCell<Option<super::Item>>,
        pub signals: RefCell<Vec<glib::SignalHandlerId>>,
    }
    #[glib::object_subclass]
    impl ObjectSubclass for Tile {
        const NAME: &'static str = "RetagTile";
        type Type = super::Tile;
        type ParentType = gtk::Box;
        fn class_init(class: &mut Self::Class) {
            class.set_css_name("retag-photo");
        }
    }
    impl ObjectImpl for Tile {
        fn constructed(&self) {
            self.parent_constructed();
            let b = self.obj();
            b.set_orientation(gtk::Orientation::Vertical);
            let picture = gtk::Overlay::builder().child(&self.frame).build();
            self.blank.add_css_class("help");
            picture.add_overlay(&self.blank);
            let tick = icon("check");
            tick.add_css_class("tick");
            tick.set_halign(gtk::Align::Start);
            tick.set_valign(gtk::Align::Start);
            picture.add_overlay(&tick);
            // The keyboard has the space bar for this, so the button is only there for the mouse
            let zoom = icon_button("zoom-in", "See it large (Space)");
            zoom.add_css_class("zoom");
            zoom.set_can_focus(false);
            zoom.set_halign(gtk::Align::End);
            zoom.set_valign(gtk::Align::Start);
            picture.add_overlay(&zoom);
            let _ = self.zoom.set(zoom);
            b.append(&picture);

            for l in [&self.name, &self.sub, &self.note] {
                l.set_xalign(0.0);
                l.set_max_width_chars(1);
                l.set_hexpand(true);
            }
            self.name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            self.name.add_css_class("name");
            b.append(&self.name);
            let line = gtk::Box::builder().css_classes(["sub"]).build();
            let complete = icon("check-circle");
            line.append(&complete);
            let _ = self.complete.set(complete);
            self.sub.set_ellipsize(gtk::pango::EllipsizeMode::End);
            line.append(&self.sub);
            b.append(&line);
            let line = gtk::Box::builder().css_classes(["note"]).build();
            let sign = icon("error");
            sign.set_valign(gtk::Align::Start);
            line.append(&sign);
            self.note.set_wrap(true);
            self.note.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            line.append(&self.note);
            b.append(&line);
        }
    }
    impl WidgetImpl for Tile {}
    impl BoxImpl for Tile {}
}

glib::wrapper! {
    pub struct Item(ObjectSubclass<imp::Item>);
}
impl Item {
    pub fn new(path: &Path) -> Self {
        let item: Self = glib::Object::new();
        let imp = item.imp();
        imp.photo.replace(Photo { path: path.into(), ..Photo::default() });
        imp.loading.set(true);
        let key = |s: &str| glib::FilenameCollationKey::from(s);
        let _ = imp.order.set([key(&path.file_stem().unwrap_or_default().to_string_lossy()), key(&path.to_string_lossy())]);
        item
    }
    pub fn photo(&self) -> std::cell::Ref<'_, Photo> {
        self.imp().photo.borrow()
    }
    pub fn name(&self) -> String {
        self.photo().path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
    pub fn is_loading(&self) -> bool {
        self.imp().loading.get()
    }
    pub fn problem(&self) -> Option<String> {
        self.imp().problem.borrow().clone()
    }
    pub fn update(&self, photo: Option<Photo>, problem: Option<String>) {
        let imp = self.imp();
        if let Some(p) = photo {
            // Which file this is never changes, however it was reached
            let path = self.photo().path.clone();
            imp.photo.replace(Photo { path, ..p });
        }
        imp.problem.replace(problem);
        imp.loading.set(false);
        self.set_revision(self.revision() + 1);
    }
    /// Can be written to
    pub fn is_target(&self) -> bool {
        let p = self.photo();
        p.writable && p.error.is_none() && !self.is_loading()
    }
    /// Lacks what the filter looks for
    pub fn fits(&self, show: &str) -> bool {
        let p = self.photo();
        match show {
            "all" => true,
            _ if p.raw || p.error.is_some() || self.is_loading() => false,
            "bare" => CHECKS.iter().all(|c| !has(&p.values, c)),
            check => !has(&p.values, check),
        }
    }
    /// One line on what the photo lacks, and whether it is complete
    pub fn state(&self) -> (String, bool) {
        let p = self.photo();
        if self.is_loading() {
            return ("Reading".into(), false);
        }
        if p.error.is_some() {
            return ("Could not be read".into(), false);
        }
        let missing: Vec<&str> = CHECKS.into_iter().filter(|c| !has(&p.values, c)).collect();
        let text = match missing.len() {
            0 => "Nothing missing".into(),
            5 => "No metadata".into(),
            _ => format!("No {}", missing.join(", ")),
        };
        let full = missing.is_empty();
        (if !p.raw { text } else if full { "RAW, read only".into() } else { format!("RAW, read only. {text}") }, full)
    }
    pub fn by_name(&self, other: &Self) -> std::cmp::Ordering {
        self.imp().order.get().cmp(&other.imp().order.get())
    }
    /// Photos without a date come last either way
    pub fn by_date(&self, other: &Self, newest: bool) -> std::cmp::Ordering {
        let (a, b) = (self.photo().values.get("date").cloned(), other.photo().values.get("date").cloned());
        match (a, b) {
            (Some(a), Some(b)) if a != b => if newest { b.cmp(&a) } else { a.cmp(&b) },
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            _ => self.by_name(other),
        }
    }
}

glib::wrapper! {
    pub struct Tile(ObjectSubclass<imp::Tile>) @extends gtk::Box, gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}
impl Default for Tile {
    fn default() -> Self {
        glib::Object::new()
    }
}
impl Tile {
    pub fn set_size(&self, size: i32) {
        self.imp().frame.set_size(size);
    }
    pub fn zoom(&self) -> &gtk::Button {
        self.imp().zoom.get().expect("made with the tile")
    }
    pub fn item(&self) -> Option<Item> {
        self.imp().item.borrow().clone()
    }
    pub fn bind(&self, item: &Item) {
        let show = glib::clone!(#[weak(rename_to = tile)] self, move |item: &Item| tile.show(item));
        let imp = self.imp();
        imp.signals.replace(vec![item.connect_revision_notify(show.clone()), item.connect_thumb_notify(show)]);
        imp.item.replace(Some(item.clone()));
        item.imp().bound.set(item.imp().bound.get() + 1);
        self.show(item);
    }
    pub fn unbind(&self) {
        if let Some(item) = self.imp().item.take() {
            item.imp().bound.set(item.imp().bound.get().saturating_sub(1));
            for s in self.imp().signals.take() {
                item.disconnect(s);
            }
        }
        self.imp().frame.set_texture(None);
    }
    fn show(&self, item: &Item) {
        let imp = self.imp();
        let thumb = item.thumb();
        imp.blank.set_text(if thumb.is_none() && item.imp().thumb_failed.get() { "No preview" } else { "" });
        imp.frame.set_texture(thumb);
        let (state, full) = item.state();
        let name = item.name();
        imp.name.set_text(&name);
        imp.sub.set_text(&state);
        imp.complete.get().expect("made with the tile").set_visible(full);
        let note = item.problem().or_else(|| item.photo().error.clone());
        if let Some(line) = imp.note.parent() {
            line.set_visible(note.is_some());
        }
        imp.note.set_text(note.as_deref().unwrap_or(""));
        self.set_tooltip_text(Some(&item.photo().path.to_string_lossy()));
        self.update_property(&[gtk::accessible::Property::Label(&format!("{name}. {state}. {}", note.unwrap_or_default()))]);
    }
}
