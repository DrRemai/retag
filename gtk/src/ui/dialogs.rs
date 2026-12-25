//! Saving and editing presets, and copying values from another photo.
use super::form::group_icon;
use super::widgets::{button, centred, dropdown, icon, outlined, set_text};
use super::{App, Say, describe, on, plural};
use crate::fields::{FIELDS, GROUPS, Values, field, group_label, normalize, shown};
use crate::store::Preset;
use futures_channel::oneshot;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use serde_json::json;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

/// Lies over the window, with Cancel and one thing to do. Without a name for that, there is only a way to close it.
pub struct Dialog {
    app: Weak<App>,
    /// The dark area around the dialog
    pub scrim: gtk::Box,
    pub body: gtk::Box,
    pub actions: gtk::Box,
    pub ok: gtk::Button,
    /// Whoever this dialog belongs to is let go of when it closes
    closed: RefCell<Option<Box<dyn FnOnce()>>>,
}
impl Dialog {
    pub fn new(app: &Rc<App>, title: &str, ok: Option<&str>, width: i32) -> Rc<Self> {
        let body = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(16)
            .accessible_role(gtk::AccessibleRole::Dialog).css_classes(["dialog"]).build();
        body.update_property(&[gtk::accessible::Property::Label(title), gtk::accessible::Property::Modal(true)]);
        body.append(&gtk::Label::builder().label(title).xalign(0.0).wrap(true).css_classes(["headline"]).build());
        let scrim = gtk::Box::builder().css_classes(["scrim"]).build();
        scrim.append(&centred(&body, width));
        let actions = gtk::Box::builder().spacing(8).css_classes(["actions"]).build();
        actions.append(&gtk::Box::builder().hexpand(true).build());
        let button_ok = button("filled", None, ok.unwrap_or("Done"));
        let me = Rc::new(Self { app: Rc::downgrade(app), scrim, body, actions, ok: button_ok, closed: RefCell::default() });
        if ok.is_some() {
            let cancel = button("text", None, "Cancel");
            cancel.connect_clicked(glib::clone!(#[weak] me, move |_| me.close()));
            me.actions.append(&cancel);
        } else {
            me.ok.connect_clicked(glib::clone!(#[weak] me, move |_| me.close()));
        }
        me.actions.append(&me.ok);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(#[weak] me, #[upgrade_or] glib::Propagation::Proceed, move |_, key, _, _| {
            if key == gdk::Key::Escape {
                me.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }));
        me.scrim.add_controller(keys);
        me
    }
    pub fn add(&self, w: &impl IsA<gtk::Widget>) {
        self.body.append(w);
    }
    /// Shows the dialog, with the keyboard on `first`
    pub fn open(&self, first: Option<&gtk::Widget>, closed: impl FnOnce() + 'static) {
        self.body.append(&self.actions);
        self.closed.replace(Some(Box::new(closed)));
        if let Some(app) = self.app.upgrade() {
            app.lay_over(&self.scrim);
            app.window.set_default_widget(Some(&self.ok));
        }
        if !first.is_some_and(WidgetExt::grab_focus) {
            self.scrim.child_focus(gtk::DirectionType::TabForward);
        }
    }
    pub fn is_open(&self) -> bool {
        self.scrim.parent().is_some()
    }
    pub fn close(&self) {
        if self.is_open() && let Some(app) = self.app.upgrade() {
            app.window.set_default_widget(gtk::Widget::NONE);
            app.lift(&self.scrim);
            if let Some(closed) = self.closed.take() {
                closed();
            }
        }
    }
}
pub fn help(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).wrap(true).css_classes(["help"]).build()
}
/// A list that is as high as its lines, up to a share of the window
pub fn list(app: &App, share: f64) -> (gtk::ListBox, gtk::ScrolledWindow) {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    let highest = (f64::from(app.window.height()) * share) as i32;
    let scroll = gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(highest.max(120))
        .overlay_scrolling(false).overflow(gtk::Overflow::Hidden).css_classes(["list"]).build();
    (list, scroll)
}
pub fn row(inside: &impl IsA<gtk::Widget>) -> gtk::ListBoxRow {
    gtk::ListBoxRow::builder().child(inside).activatable(false).focusable(false).build()
}

/// A list of values to tick, for "Save as preset" and "Copy from a photo" alike
pub struct Chooser {
    pub dialog: Rc<Dialog>,
    pub name: gtk::Entry,
    pub group: gtk::DropDown,
    pub ticks: Vec<(&'static str, gtk::CheckButton)>,
}
pub struct Chosen {
    pub name: String,
    pub group: String,
    pub fields: Values,
}
impl Chooser {
    /// `preset` holds the suggested name and group
    fn open(app: &Rc<App>, title: &str, hint: &str, ok: &str, values: Values, checked: impl Fn(&str) -> bool, preset: Option<(&str, &str)>) -> (Rc<Self>, oneshot::Receiver<Option<Chosen>>) {
        let dialog = Dialog::new(app, title, Some(ok), 520);
        let name = gtk::Entry::builder().hexpand(true).activates_default(true).build();
        let group = dropdown(&gtk::StringList::new(&GROUPS.each_ref().map(|g| g.label)), false);
        group.set_hexpand(true);
        if let Some((guess, id)) = preset {
            name.set_text(guess);
            group.set_selected(GROUPS.iter().position(|g| g.id == id).unwrap_or(0) as u32);
            let line = gtk::Grid::builder().column_spacing(12).column_homogeneous(true).build();
            for (text, w, at, wide) in [("Name", name.upcast_ref::<gtk::Widget>(), 0, 5), ("Type", group.upcast_ref(), 5, 3)] {
                let around = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                around.append(w);
                let (field, label) = outlined(text, &around);
                label.set_mnemonic_widget(Some(w));
                field.set_css_classes(&["field", "float"]);
                line.attach(&field, at, 0, wide, 1);
            }
            dialog.add(&line);
        }
        dialog.add(&help(hint));
        let (rows, scroll) = list(app, 0.44);
        scroll.add_css_class("picklist");
        let mut ticks = Vec::new();
        for x in FIELDS.iter().filter(|x| values.contains_key(x.key)) {
            let text = gtk::Box::new(gtk::Orientation::Horizontal, 16);
            text.append(&gtk::Label::builder().label(x.label).xalign(0.0).width_request(150).css_classes(["help"]).build());
            let value = shown(x.key, &values[x.key]).replace('\n', " ");
            text.append(&gtk::Label::builder().label(&value).tooltip_text(&value).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build());
            let tick = gtk::CheckButton::builder().child(&text).active(checked(x.key)).build();
            tick.update_property(&[gtk::accessible::Property::Label(&format!("{}: {value}", x.label))]);
            rows.append(&row(&tick));
            ticks.push((x.key, tick));
        }
        dialog.add(&scroll);
        let c = Rc::new(Self { dialog, name, group, ticks });

        let needs_name = preset.is_some();
        let refresh = glib::clone!(#[weak] c, move || {
            c.dialog.ok.set_sensitive(c.ticks.iter().any(|(_, t)| t.is_active()) && (!needs_name || !c.name.text().trim().is_empty()));
        });
        for (_, t) in &c.ticks {
            t.connect_toggled(glib::clone!(#[strong] refresh, move |_| refresh()));
        }
        c.name.connect_changed(glib::clone!(#[strong] refresh, move |_| refresh()));
        refresh();

        let (tx, rx) = oneshot::channel();
        let tx = Rc::new(RefCell::new(Some(tx)));
        let answer = Rc::new(move |chosen: Option<Chosen>| if let Some(tx) = tx.take() { let _ = tx.send(chosen); });
        c.dialog.ok.connect_clicked(glib::clone!(#[weak] c, #[strong] answer, move |_| {
            let picked = c.ticks.iter().filter(|(_, t)| t.is_active()).map(|(k, _)| (*k, values[k].clone())).collect();
            answer(Some(Chosen { name: c.name.text().trim().into(), group: GROUPS[c.group.selected() as usize].id.into(), fields: picked }));
            c.dialog.close();
        }));
        let first: Option<&gtk::Widget> = if needs_name { Some(c.name.upcast_ref()) } else { c.ticks.first().map(|(_, t)| t.upcast_ref()) };
        let keep = c.clone();
        c.dialog.open(first, move || { answer(None); drop(keep) });
        (c, rx)
    }
}

impl App {
    /// What a preset could be made of right now: pending changes first, then what the selected photos share
    fn current_values(&self) -> Values {
        FIELDS.iter().filter(|x| x.key != "shift").filter_map(|x| {
            let edit = self.edits.borrow().get(x.key).cloned();
            let v = match edit { Some(e) => normalize(x.key, &e).ok()?, None => self.shared(x.key).value };
            (!v.is_empty()).then_some((x.key, v))
        }).collect()
    }
    pub async fn save_preset(self: Rc<Self>, group: &'static str) {
        if let Some((_, answer)) = self.preset_dialog(group) && let Ok(Some(c)) = answer.await {
            self.store_preset(c);
        }
    }
    pub fn preset_dialog(self: &Rc<Self>, group: &'static str) -> Option<(Rc<Chooser>, oneshot::Receiver<Option<Chosen>>)> {
        let values = self.current_values();
        let in_group = |k: &str| field(k).is_some_and(|x| x.group == group);
        if !values.keys().any(|k| in_group(k)) {
            self.say(&format!("Fill in something under {} first, or select a photo that has it", group_label(group)), Say::Bad);
            return None;
        }
        let guess = match group {
            "camera" => values.get("model"),
            "lens" => values.get("lensModel"),
            "place" => values.get("sublocation").or(values.get("city")),
            "credit" => values.get("artist"),
            _ => None,
        }.cloned().unwrap_or_default();
        Some(Chooser::open(self, "Save as preset", "Tick what this preset should fill in.", "Save preset", values, in_group, Some((&guess, group))))
    }
    pub fn store_preset(self: &Rc<Self>, c: Chosen) {
        let fields = c.fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        let mut presets = self.presets.borrow_mut();
        let known = presets.iter_mut().find(|p| p.group == c.group && p.name.to_lowercase() == c.name.to_lowercase());
        let verb = if let Some(p) = known {
            (p.name, p.fields) = (c.name.clone(), fields);
            "Updated"
        } else {
            presets.push(Preset { id: glib::uuid_string_random().into(), name: c.name.clone(), group: c.group, fields });
            "Saved"
        };
        drop(presets);
        self.say(&format!("{verb} the preset “{}”", c.name), Say::Info);
        self.keep_presets();
    }

    pub(super) async fn pick_source(self: Rc<Self>) {
        let d = gtk::FileDialog::builder().title("Copy values from which photo?").accept_label("Choose").build();
        if let Some(p) = self.setting("fillFolder") {
            d.set_initial_folder(Some(&gio::File::for_path(p)));
        }
        let Some(path) = d.open_future(Some(&self.window)).await.ok().and_then(|x| x.path()) else { return };
        if let Some(folder) = path.parent() {
            self.remember("fillFolder", json!(folder.to_string_lossy()));
        }
        if let Some((_, answer)) = self.copy_dialog(path).await && let Ok(Some(c)) = answer.await {
            self.fill(c.fields);
        }
    }
    pub async fn copy_dialog(self: &Rc<Self>, path: PathBuf) -> Option<(Rc<Chooser>, oneshot::Receiver<Option<Chosen>>)> {
        let engine = self.engine.clone();
        let photo = gio::spawn_blocking(move || engine.read(&path)).await.ok()?;
        let name = photo.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Some(e) = photo.error {
            self.say(&format!("{name}: {e}"), Say::Bad);
            return None;
        }
        if photo.values.is_empty() {
            self.say(&format!("{name} has no metadata to copy"), Say::Bad);
            return None;
        }
        // A phone picture is usually wanted for its place, a RAW for everything
        let raw = photo.raw;
        let wanted = move |k: &str| raw || field(k).is_some_and(|x| x.group == "place");
        Some(Chooser::open(self, &format!("Copy from {name}"), "Tick what to take over. Nothing is written until you choose Write.", "Fill in", photo.values, wanted, None))
    }
}

pub struct Manager {
    pub dialog: Rc<Dialog>,
    list: gtk::ListBox,
}
impl Manager {
    pub fn open(app: &Rc<App>) -> Rc<Self> {
        let dialog = Dialog::new(app, "Edit presets", None, 520);
        let (list, scroll) = list(app, 0.55);
        list.set_placeholder(Some(&gtk::Label::builder().label("No presets yet.").xalign(0.0).css_classes(["blank"]).build()));
        dialog.add(&scroll);
        let m = Rc::new(Self { dialog, list });
        m.fill(app);
        let keep = m.clone();
        m.dialog.open(None, move || drop(keep));
        m
    }
    fn fill(self: &Rc<Self>, app: &Rc<App>) {
        self.list.remove_all();
        for p in app.presets.borrow().iter() {
            let line = gtk::Box::builder().spacing(12).css_classes(["manage"]).build();
            let name = gtk::Entry::builder().text(&p.name).hexpand(true).width_chars(4).build();
            name.update_property(&[gtk::accessible::Property::Label("Preset name")]);
            let around = gtk::Box::builder().width_request(170).css_classes(["box"]).build();
            around.append(&name);
            let field = gtk::Box::builder().css_classes(["field", "float"]).build();
            field.append(&around);
            let what = FIELDS.iter().filter_map(|x| p.fields.get(x.key)).filter(|v| !v.is_empty()).cloned().collect::<Vec<_>>().join(", ").replace('\n', " ");
            let what = if what.is_empty() { format!("Removes {}", plural(p.fields.len(), "value")) } else { what };
            let delete = button("text", None, "Delete");
            line.append(&icon(group_icon(&p.group)));
            line.append(&field);
            line.append(&gtk::Label::builder().label(what).tooltip_text(describe(p)).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["help"]).build());
            line.append(&delete);
            self.list.append(&row(&line));

            let id = p.id.clone();
            let owner = app.clone();
            let rename = move |e: &gtk::Entry| {
                let text = e.text().trim().to_string();
                let old = owner.presets.borrow().iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
                if text.is_empty() {
                    e.set_text(&old);
                } else if text != old {
                    owner.presets.borrow_mut().iter_mut().filter(|p| p.id == id).for_each(|p| p.name = text.clone());
                    owner.keep_presets();
                }
            };
            name.connect_activate(rename.clone());
            let focus = gtk::EventControllerFocus::new();
            focus.connect_leave(glib::clone!(#[weak] name, move |_| rename(&name)));
            name.add_controller(focus);

            let id = p.id.clone();
            let m = Rc::downgrade(self);
            // The first press only asks
            delete.connect_clicked(on!(app, |b| {
                if !b.has_css_class("sure") {
                    set_text(b, "Really delete?");
                    b.add_css_class("sure");
                    return;
                }
                app.presets.borrow_mut().retain(|p| p.id != id);
                app.keep_presets();
                if let Some(m) = m.upgrade() {
                    m.fill(app);
                }
            }));
            let focus = gtk::EventControllerFocus::new();
            focus.connect_leave(glib::clone!(#[weak] delete, move |_| {
                set_text(&delete, "Delete");
                delete.remove_css_class("sure");
            }));
            delete.add_controller(focus);
        }
    }
}

impl App {
    pub fn about(self: &Rc<Self>) {
        let d = Dialog::new(self, "Retag", None, 420);
        let logo = gtk::Image::builder().icon_name(super::APP_ID).pixel_size(72).halign(gtk::Align::Start).build();
        d.body.insert_child_after(&logo, gtk::Widget::NONE);
        d.add(&help(&format!("Version {}", env!("CARGO_PKG_VERSION"))));
        d.add(&help("Puts metadata back on exported photos. ExifTool does the reading and writing. Map and place names © OpenStreetMap contributors. Icons and font by Google."));
        let keep = d.clone();
        d.open(None, move || drop(keep));
    }
}
