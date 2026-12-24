//! One photo as large as the window allows.
use super::{App, form, item::Item, on};
use crate::picture;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Viewer {
    pub root: gtk::Box,
    pub name: gtk::Label,
    pub info: gtk::Label,
    pub count: gtk::Label,
    pub picture: gtk::Picture,
    none: gtk::Label,
    pub back: gtk::Button,
    pub next: gtk::Button,
    close: gtk::Button,
    reveal: gtk::Button,
    pub item: RefCell<Option<Item>>,
    turn: Cell<u32>,
    /// The full picture has arrived, not just the thumbnail
    pub sharp: Cell<bool>,
}
impl Viewer {
    pub fn new() -> Self {
        let button = |icon: &str, tip: &str| super::icon_button(icon, tip);
        let label = |class: &str| gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes([class]).build();
        let v = Self {
            root: gtk::Box::builder().orientation(gtk::Orientation::Vertical).focusable(true).css_classes(["retag-large"]).build(),
            name: label("heading"),
            info: label("dim-label"),
            count: label("dim-label"),
            picture: gtk::Picture::builder().can_shrink(true).hexpand(true).vexpand(true).margin_start(12).margin_end(12).margin_bottom(12).build(),
            none: gtk::Label::builder().label("This file holds no picture that can be shown here.").css_classes(["dim-label"]).visible(false).halign(gtk::Align::Center).valign(gtk::Align::Center).build(),
            back: button("go-previous-symbolic", "Previous photo (left arrow)"),
            next: button("go-next-symbolic", "Next photo (right arrow)"),
            close: button("window-close-symbolic", "Back to the photos (Space)"),
            reveal: button("folder-open-symbolic", "Show the file in its folder"),
            item: RefCell::default(),
            turn: Cell::default(),
            sharp: Cell::default(),
        };
        let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).hexpand(true).build();
        text.append(&v.name);
        text.append(&v.info);
        let bar = gtk::Box::builder().spacing(8).margin_top(6).margin_bottom(6).margin_start(12).margin_end(6).build();
        bar.append(&text);
        v.count.set_ellipsize(gtk::pango::EllipsizeMode::None);
        bar.append(&v.count);
        for b in [&v.back, &v.next, &v.reveal, &v.close] {
            b.add_css_class("flat");
            // The keyboard stays with the picture, so the space bar still closes it after using the mouse
            b.set_focus_on_click(false);
            bar.append(b);
        }
        let stage = gtk::Overlay::builder().child(&v.picture).build();
        stage.add_overlay(&v.none);
        v.root.append(&bar);
        v.root.append(&stage);
        v
    }

    pub fn connect(app: &Rc<App>) {
        let v = &app.viewer;
        v.close.connect_clicked(on!(app, |_| app.close_viewer()));
        v.back.connect_clicked(on!(app, |_| app.step(-1)));
        v.next.connect_clicked(on!(app, |_| app.step(1)));
        v.reveal.connect_clicked(on!(app, |_| if let Some(item) = app.viewer.item.borrow().as_ref() {
            let file = gio::File::for_path(&item.photo().path);
            gtk::FileLauncher::new(Some(&file)).open_containing_folder(Some(&app.window), gio::Cancellable::NONE, |_| {});
        }));
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        keys.connect_key_pressed(on!(app, |_, key, _, _| {
            let on_button = gtk::prelude::GtkWindowExt::focus(&app.window).is_some_and(|w| w.is::<gtk::Button>());
            match key {
                gdk::Key::Left => app.step(-1),
                gdk::Key::Right => app.step(1),
                gdk::Key::Escape => app.close_viewer(),
                gdk::Key::space if !on_button => app.close_viewer(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }));
        v.root.add_controller(keys);
    }
}
impl Default for Viewer {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn open_viewer(self: &Rc<Self>, item: &Item) {
        self.pages.set_visible_child_name("viewer");
        self.view(item);
        // A double click still moves the keyboard to the photo it hit, so this has to come after it
        self.viewer.root.grab_focus();
        glib::idle_add_local_once(glib::clone!(#[strong(rename_to = root)] self.viewer.root, move || { root.grab_focus(); }));
    }
    pub fn close_viewer(&self) {
        self.pages.set_visible_child_name("main");
        self.viewer.turn.set(self.viewer.turn.get() + 1);
        self.viewer.picture.set_paintable(gdk::Paintable::NONE);
        if let Some(at) = self.viewer.item.take().and_then(|i| self.position(&i)) {
            // The photos can only take the keyboard once they are back in view
            glib::idle_add_local_once(glib::clone!(#[strong(rename_to = grid)] self.grid, move || {
                grid.scroll_to(at, gtk::ListScrollFlags::FOCUS, None);
                grid.grab_focus();
            }));
        }
    }
    pub fn step(self: &Rc<Self>, by: i32) {
        let at = self.viewer.item.borrow().as_ref().and_then(|i| self.position(i));
        let next = at.and_then(|at| at.checked_add_signed(by)).and_then(|at| self.selection.item(at)).and_downcast::<Item>();
        if let Some(next) = next {
            self.view(&next);
        }
    }
    fn view(self: &Rc<Self>, item: &Item) {
        let v = &self.viewer;
        let turn = v.turn.get() + 1;
        v.turn.set(turn);
        v.item.replace(Some(item.clone()));
        let (at, all) = (self.position(item).unwrap_or(0), self.selection.n_items());
        v.name.set_text(&item.name());
        v.name.set_tooltip_text(Some(&item.photo().path.to_string_lossy()));
        let facts: Vec<String> = ["camera", "lens", "exposure", "date"].iter().flat_map(|g| form::summary_keys(g)).filter(|k| **k != "make").filter_map(|k| item.photo().values.get(k).map(|x| form::in_words(k, x))).collect();
        v.info.set_text(&if facts.is_empty() { item.state().0 } else { facts.join(", ") });
        v.count.set_text(&format!("{} of {all}", at + 1));
        v.back.set_sensitive(at > 0);
        v.next.set_sensitive(at + 1 < all);
        // The thumbnail fills in until the real picture has loaded
        v.sharp.set(false);
        v.none.set_visible(false);
        v.picture.set_content_fit(gtk::ContentFit::Contain);
        v.picture.set_paintable(item.thumb().as_ref());
        v.picture.set_alternative_text(Some(&item.name()));

        let max = (self.window.width().max(self.window.height()) * self.window.scale_factor()).clamp(1600, 4096);
        let (engine, photo) = (self.engine.clone(), item.photo().clone());
        glib::spawn_future_local(on!(self => app, async move {
            let big = gio::spawn_blocking(move || picture::load(&engine, &photo.path, photo.raw, photo.turn, max, true)).await.ok().flatten();
            let v = &app.viewer;
            if v.turn.get() != turn {
                return; // already on to the next one
            }
            if let Some(big) = big {
                v.picture.set_content_fit(gtk::ContentFit::ScaleDown);
                v.picture.set_paintable(Some(&big.texture()));
            } else {
                v.none.set_visible(v.picture.paintable().is_none());
            }
            v.sharp.set(true);
        }));
    }
}
