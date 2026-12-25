//! One photo as large as the window allows.
use super::widgets::icon_button;
use super::{App, form, item::Item, on};
use crate::picture;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Viewer {
    /// The dark area around the sheet
    pub root: gtk::Box,
    stage: gtk::Overlay,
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
        let label = |class: &str| gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes([class]).build();
        let side = |name: &str, tip: &str, at: gtk::Align| {
            let b = icon_button(name, tip);
            b.set_halign(at);
            b
        };
        let v = Self {
            root: gtk::Box::builder().css_classes(["scrim"]).build(),
            stage: gtk::Overlay::builder().focusable(true).vexpand(true).overflow(gtk::Overflow::Hidden).css_classes(["stage"]).build(),
            name: label("name"),
            info: label("help"),
            count: label("help"),
            picture: gtk::Picture::builder().can_shrink(true).hexpand(true).vexpand(true).build(),
            none: gtk::Label::builder().label("This file holds no picture that can be shown here.").css_classes(["help"]).visible(false).halign(gtk::Align::Center).valign(gtk::Align::Center).build(),
            back: side("chevron-left", "Previous photo (left arrow)", gtk::Align::Start),
            next: side("chevron-right", "Next photo (right arrow)", gtk::Align::End),
            close: icon_button("close", "Close (Space)"),
            reveal: icon_button("folder-open", "Show the file in its folder"),
            item: RefCell::default(),
            turn: Cell::default(),
            sharp: Cell::default(),
        };
        let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).hexpand(true).build();
        text.append(&v.name);
        text.append(&v.info);
        let bar = gtk::Box::builder().spacing(8).css_classes(["bar"]).build();
        bar.append(&text);
        v.count.set_ellipsize(gtk::pango::EllipsizeMode::None);
        v.count.set_margin_end(8);
        for w in [v.count.upcast_ref::<gtk::Widget>(), v.reveal.upcast_ref(), v.close.upcast_ref()] {
            bar.append(w);
        }
        v.stage.set_child(Some(&v.picture));
        for w in [v.none.upcast_ref::<gtk::Widget>(), v.back.upcast_ref(), v.next.upcast_ref()] {
            v.stage.add_overlay(w);
        }
        // The keyboard stays with the picture, so the space bar still closes it after using the mouse
        for b in [&v.back, &v.next, &v.reveal, &v.close] {
            b.set_focus_on_click(false);
        }
        let sheet = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).hexpand(true).accessible_role(gtk::AccessibleRole::Dialog).css_classes(["dialog", "viewer"]).build();
        sheet.update_property(&[gtk::accessible::Property::Label("Large view"), gtk::accessible::Property::Modal(true)]);
        sheet.append(&bar);
        sheet.append(&v.stage);
        v.root.append(&sheet);
        v
    }

    pub fn is_open(&self) -> bool {
        self.root.parent().is_some()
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
        // A click on the picture or beside the sheet closes it
        for w in [v.root.upcast_ref::<gtk::Widget>(), v.stage.upcast_ref()] {
            let click = gtk::GestureClick::new();
            click.connect_released(on!(app, |g, _, x, y| {
                let hit = g.widget().and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
                if hit.is_some_and(|h| h == app.viewer.root || h == app.viewer.stage || h == app.viewer.picture || h == app.viewer.none) {
                    app.close_viewer();
                }
            }));
            w.add_controller(click);
        }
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
        if self.viewer.is_open() {
            return;
        }
        self.lay_over(&self.viewer.root);
        self.view(item);
        self.viewer.stage.grab_focus();
    }
    pub fn close_viewer(&self) {
        if !self.viewer.is_open() {
            return;
        }
        self.lift(&self.viewer.root);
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
